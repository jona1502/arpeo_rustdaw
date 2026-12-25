//! Der Wiedergabeplan (ADR 0019): ein unveraenderlicher Schnappschuss des Arrangements.
//!
//! Die app baut einen [`Plan`] ausserhalb des Audio Threads aus Projekt und geladenen Quellen
//! und reicht ihn mit `CommandSender::set_plan` an die Engine. Der Plan ist reine Daten: Zeiten
//! stehen schon in Samples der Engine Rate, die Engine rechnet im Audio Thread keine Tempo Karte,
//! nur die Umrechnung zwischen Tick und Sample fuer `Seek` und die Positionsmeldung, ohne
//! Allokation per Binaersuche in der [`TempoTable`].
//!
//! Wer den Plan baut, darf ungepruefte Werte eintragen: [`Plan::normalize`] (laeuft in
//! `set_plan` auf der Seite der Oberflaeche) saettigt Laengen, begrenzt Pegel, sortiert und
//! entfernt Unbrauchbares, ohne zu paniken. Die Engine begrenzt jeden Index trotzdem selbst.
//!
//! Audio Quellen liegen in [`ClipAudio`] hinter einem `Arc`, mehrere Bereiche teilen sich eine
//! Quelle. Freigegeben wird eine Quelle nur zusammen mit einem Plan, den die Engine ueber den
//! Rueckgabe Ring zurueckschickt, also nie im Audio Thread.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::stream::StreamCell;

use crate::graph::{Edge, Graph, GraphError, NodeId, Ports};
use crate::guide::Guide;
use crate::insert::{INSERT_SLOTS, InsertKind};
use crate::plan_mix::PLAN_MIX_TRACKS;
use rustdaw_dsp::sample_player::{PlayerParams, Sample};
use rustdaw_dsp::synth::SynthParams;
use rustdaw_model::{ParamDescriptor, PointCurve};

/// Samples je Tick, wenn eine Tempo Tabelle ohne brauchbaren Abschnitt gebaut wird:
/// 120 BPM bei 960 Ticks je Viertel und 48 kHz.
pub const DEFAULT_SAMPLES_PER_TICK: f64 = 25.0;

/// Groesster linearer Pegel eines Bereichs (rund +24 dB).
pub const MAX_REGION_GAIN: f32 = 16.0;
/// Groesster linearer Pegel einer Plan Spur (rund +12 dB).
pub const MAX_TRACK_GAIN: f32 = 4.0;

/// Laengster Klick des Metronoms in Frames (eine Sekunde bei 48 kHz). [`Plan::normalize`] kuerzt
/// laengere, damit die Engine nur nahe Klicks pruefen muss.
pub const MAX_CLICK_FRAMES: u64 = 48_000;
/// Obergrenze des Vorzaehlers in Sekunden.
pub const MAX_COUNT_IN_SECONDS: u64 = 30;

/// Hoechste Tonhoehe einer Note (MIDI).
const MAX_PITCH: u8 = 127;

/// Spielraum der Gleitkomma Rechnung beim Runden zwischen Tick und Sample.
const EPS: f64 = 1e-6;

/// Quelle eines gestreamten Bereichs (ADR 0026, Nachtrag "Einbindung in den Plan"): liefert
/// verschraenktes Stereo der Engine Rate der Reihe nach. Alle Methoden laufen im Audio Thread,
/// sie duerfen nicht allokieren, sperren oder warten. Die `io` Seite stellt einen Adapter fuer
/// ihren `StreamReader`, Tests eine Quelle aus dem Speicher.
pub trait FrameSource: Send {
    /// Position des naechsten Frames, den `read` liefert.
    fn position(&mut self) -> u64;
    /// Ob keine Suche aussteht. Davor liefert `read` nichts, `position` ist noch die alte.
    fn ready(&mut self) -> bool;
    /// Fordert eine Suche an. Sie wirkt erst, wenn `ready` wieder `true` meldet.
    fn seek(&mut self, frame: u64);
    /// Liest hoechstens `out.len() / 2` Frames, liefert deren Zahl. Weniger als gefragt ist ein
    /// Unterlauf oder das Dateiende.
    fn read(&mut self, out: &mut [f32]) -> usize;
}

/// Eine Audio Quelle: Stereo, getrennte Kanaele, Rate der Engine, unveraenderlich. Entweder im
/// Speicher ([`ClipAudio::new`]) oder gestreamt ([`ClipAudio::streamed`]): dann hat sie nur Laenge
/// und Kennung, den veraenderlichen Strom ([`StreamCell`]) haelt der Plan in `Plan::streams`,
/// ein Strom je Bereich, denn er ist nur vorwaerts lesbar.
///
/// Die Engine haengt nicht von `io` ab, die app wandelt `io::AudioBuffer` mit [`ClipAudio::new`].
pub struct ClipAudio {
    left: Box<[f32]>,
    right: Box<[f32]>,
    /// Kennung und Laenge, wenn gestreamt.
    stream: Option<(u64, usize)>,
}

static NEXT_STREAM_ID: AtomicU64 = AtomicU64::new(1);

impl ClipAudio {
    /// Stereo aus zwei Kanaelen. Ist einer laenger, wird er auf die Laenge des anderen gekuerzt.
    pub fn new(mut left: Vec<f32>, mut right: Vec<f32>) -> Self {
        let len = left.len().min(right.len());
        left.truncate(len);
        right.truncate(len);
        Self {
            left: left.into_boxed_slice(),
            right: right.into_boxed_slice(),
            stream: None,
        }
    }

    /// Mono, auf beide Kanaele gedoppelt.
    pub fn mono(samples: Vec<f32>) -> Self {
        Self::new(samples.clone(), samples)
    }

    /// Gestreamte Quelle von `frames` Frames mit neuer Kennung. Der Plan braucht dazu eine
    /// [`StreamCell`], die mit [`StreamCell::new`] aus diesem Wert entsteht und in
    /// `Plan::streams` liegt. Ohne sie spielt der Bereich Stille.
    pub fn streamed(frames: usize) -> Self {
        Self {
            left: Box::default(),
            right: Box::default(),
            stream: Some((NEXT_STREAM_ID.fetch_add(1, Ordering::Relaxed), frames)),
        }
    }

    /// Laenge in Frames.
    pub fn len(&self) -> usize {
        match self.stream {
            Some((_, frames)) => frames,
            None => self.left.len().min(self.right.len()),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Ob die Quelle gestreamt wird. Dann sind [`ClipAudio::left`] und [`ClipAudio::right`] leer.
    pub fn is_streamed(&self) -> bool {
        self.stream.is_some()
    }

    /// Kennung der gestreamten Quelle, die ihre [`StreamCell`] im Plan findet.
    pub fn stream_id(&self) -> Option<u64> {
        self.stream.map(|(id, _)| id)
    }

    pub fn left(&self) -> &[f32] {
        &self.left
    }

    pub fn right(&self) -> &[f32] {
        &self.right
    }
}

impl std::fmt::Debug for ClipAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipAudio")
            .field("frames", &self.len())
            .finish()
    }
}

/// Ein Abschnitt konstanten Tempos: ab `tick` (zugleich `sample`) dauert ein Tick
/// `samples_per_tick` Samples.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TempoSegment {
    pub tick: u64,
    pub sample: u64,
    pub samples_per_tick: f64,
}

/// Tempo Tabelle des Plans, nach Tick sortiert, nie leer, erster Abschnitt bei Tick 0 und Sample 0.
///
/// Die Samples der Abschnitte steigen nie, so laesst sich in beide Richtungen per Binaersuche
/// umrechnen, ohne Allokation. Ein Tick beginnt auf dem ersten Sample an oder nach seiner exakten
/// Lage (aufgerundet), ein Sample gehoert zu dem Tick, in dem es liegt (abgerundet). Damit gilt
/// `sample_to_tick(tick_to_sample(t)) == t`, solange ein Tick mindestens zwei Samples dauert
/// (bei 960 PPQ und 44,1 kHz bis ueber 1000 BPM).
#[derive(Debug, Clone, PartialEq)]
pub struct TempoTable {
    segments: Box<[TempoSegment]>,
}

impl TempoTable {
    /// Baut die Tabelle aus Abschnitten in beliebigem Zustand.
    ///
    /// Abschnitte mit nicht endlichem oder nicht positivem Tempo fallen weg, bei gleichem Tick
    /// gilt der letzte. Fehlt ein Abschnitt bei Tick 0, gilt das erste Tempo ab dort. Der erste
    /// Abschnitt beginnt immer bei Sample 0, ein Sample kleiner als das des Vorgaengers wird auf
    /// dieses angehoben. Ohne brauchbaren Abschnitt gilt [`DEFAULT_SAMPLES_PER_TICK`].
    pub fn new(mut segments: Vec<TempoSegment>) -> Self {
        segments.retain(|s| valid_spt(s.samples_per_tick));
        // Stabil: bei gleichem Tick bleibt die Reihenfolge der Eingabe, der letzte gewinnt.
        segments.sort_by_key(|s| s.tick);
        let mut out: Vec<TempoSegment> = Vec::with_capacity(segments.len() + 1);
        for seg in segments {
            match out.last_mut() {
                Some(last) if last.tick == seg.tick => *last = seg,
                _ => out.push(seg),
            }
        }
        match out.first_mut() {
            None => return Self::default(),
            Some(first) if first.tick > 0 => {
                let spt = first.samples_per_tick;
                out.insert(
                    0,
                    TempoSegment {
                        tick: 0,
                        sample: 0,
                        samples_per_tick: spt,
                    },
                );
            }
            Some(first) => first.sample = 0,
        }
        let mut prev = 0;
        for seg in &mut out {
            seg.sample = seg.sample.max(prev);
            prev = seg.sample;
        }
        Self {
            segments: out.into_boxed_slice(),
        }
    }

    /// Ein einziges Tempo ueber den ganzen Song. Ein unbrauchbarer Wert ergibt
    /// [`DEFAULT_SAMPLES_PER_TICK`].
    pub fn constant(samples_per_tick: f64) -> Self {
        let samples_per_tick = if valid_spt(samples_per_tick) {
            samples_per_tick
        } else {
            DEFAULT_SAMPLES_PER_TICK
        };
        Self {
            segments: Box::new([TempoSegment {
                tick: 0,
                sample: 0,
                samples_per_tick,
            }]),
        }
    }

    /// Rechnet Tempo Wechsel `(tick, bpm)` in Abschnitte um.
    ///
    /// Die Samples der Abschnitte werden ueber die exakte Summe gerechnet und erst dann gerundet,
    /// Rundungsfehler laufen also nicht ueber viele Wechsel auf. Wechsel mit unbrauchbarem Tempo
    /// fallen weg, Rate oder PPQ 0 ergeben das Standardtempo.
    pub fn from_bpm(sample_rate: u32, ppq: u32, changes: &[(u64, f64)]) -> Self {
        if sample_rate == 0 || ppq == 0 {
            return Self::default();
        }
        let scale = f64::from(sample_rate) * 60.0 / f64::from(ppq);
        let mut changes: Vec<(u64, f64)> = changes
            .iter()
            .filter(|&&(_, bpm)| bpm.is_finite() && bpm > 0.0)
            .map(|&(tick, bpm)| (tick, scale / bpm))
            .filter(|&(_, spt)| valid_spt(spt))
            .collect();
        changes.sort_by_key(|&(tick, _)| tick);
        let mut segments: Vec<TempoSegment> = Vec::with_capacity(changes.len());
        let mut exact = 0.0f64;
        for (tick, spt) in changes {
            if let Some(prev) = segments.last() {
                exact += tick.saturating_sub(prev.tick) as f64 * prev.samples_per_tick;
            }
            segments.push(TempoSegment {
                tick,
                // `as` saettigt, auch bei unendlich.
                sample: exact.round() as u64,
                samples_per_tick: spt,
            });
        }
        Self::new(segments)
    }

    pub fn segments(&self) -> &[TempoSegment] {
        &self.segments
    }

    /// Erstes Sample, das zu `tick` gehoert.
    ///
    /// Ohne Allokation und ohne Panic, ein Ueberlauf saettigt.
    pub fn tick_to_sample(&self, tick: u64) -> u64 {
        let i = self
            .segments
            .partition_point(|s| s.tick <= tick)
            .saturating_sub(1);
        let Some(seg) = self.segments.get(i) else {
            return 0;
        };
        let exact = tick.saturating_sub(seg.tick) as f64 * seg.samples_per_tick;
        seg.sample
            .saturating_add((exact - EPS).ceil().max(0.0) as u64)
    }

    /// Genaue Lage von `sample` in Ticks mit Bruchteil und die Dauer eines Ticks dort.
    ///
    /// Ohne Allokation und ohne Panic.
    pub fn at_sample(&self, sample: u64) -> (f64, f64) {
        let i = self
            .segments
            .partition_point(|s| s.sample <= sample)
            .saturating_sub(1);
        let Some(seg) = self.segments.get(i) else {
            return (0.0, DEFAULT_SAMPLES_PER_TICK);
        };
        let into = sample.saturating_sub(seg.sample) as f64 / seg.samples_per_tick;
        (seg.tick as f64 + into, seg.samples_per_tick)
    }

    /// Tick, in dem `sample` liegt.
    ///
    /// Ohne Allokation und ohne Panic, ein Ueberlauf saettigt.
    pub fn sample_to_tick(&self, sample: u64) -> u64 {
        let i = self
            .segments
            .partition_point(|s| s.sample <= sample)
            .saturating_sub(1);
        let Some(seg) = self.segments.get(i) else {
            return 0;
        };
        let exact = sample.saturating_sub(seg.sample) as f64 / seg.samples_per_tick;
        seg.tick.saturating_add((exact + EPS).floor() as u64)
    }
}

fn valid_spt(spt: f64) -> bool {
    spt.is_finite() && spt > 0.0
}

/// Nicht endlich wird 0, sonst auf `lo..=hi` begrenzt.
fn finite_clamp(x: f32, lo: f32, hi: f32) -> f32 {
    if x.is_finite() { x.clamp(lo, hi) } else { 0.0 }
}

impl Default for TempoTable {
    fn default() -> Self {
        Self::constant(DEFAULT_SAMPLES_PER_TICK)
    }
}

/// Send Plaetze je Plan Spur, wie `rustdaw_model::SEND_SLOTS` (A bis J).
pub const MAX_SENDS: usize = 10;

/// Ein Send einer Plan Spur: ein Teil ihres Signals geht zusaetzlich in den Bus einer anderen
/// Spur (ADR 0046).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanSend {
    /// Index der Plan Spur, in deren Bus der Send mischt. [`Plan::normalize`] verwirft Ziele,
    /// die es nicht gibt, die Spur selbst, Kreise und alles ab `PLAN_MIX_TRACKS`.
    pub target: usize,
    /// Sendepegel linear, 0 fuer einen stummen Send. Begrenzt auf `0..=MAX_TRACK_GAIN`.
    pub level: f32,
    /// Abgriff nach den Inserts, aber vor Pegel, Pan, Mute und Solo der Spur. Sonst dahinter.
    pub pre_fader: bool,
    /// Balance des Sends von -1.0 links bis 1.0 rechts, 0 Mitte. Die Mitte laesst beide Seiten
    /// unveraendert, sonst wird nur die Gegenseite leiser. [`Plan::normalize`] begrenzt, nicht
    /// endlich wird 0.
    pub pan: f32,
}

/// Hoechstens so viele Schluessel und ebenso viele Abgriffe je Plan, [`Plan::normalize`] kuerzt.
pub const PLAN_MAX_CABLES: usize = 128;
/// Weitere Stereo Ausgaenge eines Plugins neben dem Haupt Ausgang.
pub const PLUGIN_TAPS: usize = 15;

/// Sidechain Quelle eines Insert Platzes einer Plan Spur. Wirkt bei Kompressor, Gate und Plugins.
///
/// Der Schluessel ist das Signal der Quelle nach ihren Inserts und vor Pegel, Pan, Mute und Solo,
/// aus demselben Stueck. Nach den Inserts, weil dort auch ein Instrument Plugin sitzt. Eine stumme
/// Spur schluesselt also weiter. Der Latenzausgleich verschiebt den Schluessel nicht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanKey {
    /// Index der Plan Spur mit dem Platz.
    pub track: usize,
    /// Der Platz in deren Insert Kette.
    pub slot: usize,
    /// Index der Plan Spur, auf die der Platz hoert.
    pub source: usize,
}

/// Ein weiterer Ausgang eines Plugins, der auf einer anderen Plan Spur spielt, vor deren Inserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanTap {
    /// Index der Plan Spur mit dem Plugin.
    pub track: usize,
    /// Der Platz in deren Insert Kette.
    pub slot: usize,
    /// Welcher weitere Ausgang, 0 bis [`PLUGIN_TAPS`] ausgeschlossen.
    pub output: usize,
    /// Index der Plan Spur, in deren Bus er geht.
    pub target: usize,
}

/// Klang des eingebauten Instruments einer Spur, siehe `notes`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlanInstrument {
    /// Subtraktiver Synth.
    Synth(SynthParams),
    /// Sampler, sein Sample steht in [`Plan::samples`]. Ohne eines schweigt die Spur.
    Sampler(PlayerParams),
}

/// Startwerte einer Plan Spur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanTrack {
    /// Linear, 1.0 ist unveraendert.
    pub gain: f32,
    /// -1.0 links bis 1.0 rechts, gleiche Leistung wie bei den Spuren des Testmusters.
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    /// Insert Kette der Spur (`0..PLAN_MIX_TRACKS`), `None` ohne Kette. Die Nummer gehoert der
    /// Spur, nicht ihrem Index im Plan: die app vergibt sie je `TrackId`, so behaelt eine Spur
    /// ihre Effekte samt Zustand, auch wenn ein neuer Plan sie an einen anderen Index legt.
    /// Siehe `plan_mix`.
    pub inserts: Option<usize>,
    /// Ausgang nach dem Fader: `None` in die Summe vor dem Master, sonst der Index der Plan Spur
    /// (eines Busses), in deren Bus das Signal geht. [`Plan::normalize`] verwirft Ziele, die es
    /// nicht gibt, die Spur selbst, Kreise und alles ab `PLAN_MIX_TRACKS`. Siehe `plan_mix`.
    pub output: Option<usize>,
    /// Sends der Spur, Platz wie im Modell (A bis J), `None` fuer einen freien Platz. Sie
    /// mischen zusaetzlich zum Ausgang in andere Busse, siehe [`PlanSend`] und `plan_mix`.
    pub sends: [Option<PlanSend>; MAX_SENDS],
    /// Klang des eingebauten Instruments, `None` fuer die Vorgabe.
    pub instrument: Option<PlanInstrument>,
}

impl Default for PlanTrack {
    fn default() -> Self {
        Self {
            gain: 1.0,
            pan: 0.0,
            mute: false,
            solo: false,
            inserts: None,
            output: None,
            sends: [None; MAX_SENDS],
            instrument: None,
        }
    }
}

/// Hoechstens so viele Automation Lanes wertet die Engine aus (ADR 0040). [`Plan::normalize`]
/// behaelt die ersten, der Rest faellt weg. Wie viele es waren, meldet der Plan Bau ausserhalb
/// des Audio Threads.
pub const PLAN_MAX_LANES: usize = 256;

/// Leisester Wert einer Lautstaerke Lane in dB. Dieser Wert und alles darunter gilt als stumm
/// (lineare Verstaerkung 0), wie der Pegel Regler der Oberflaeche.
pub const LANE_SILENT_DB: f32 = -72.0;
/// Lautester Wert einer Lautstaerke Lane in dB, entspricht [`MAX_TRACK_GAIN`] (rund +12 dB).
pub const LANE_MAX_DB: f32 = 12.041_2;

/// Lautester Wert der Master Lane in dB, entspricht dem Master Maximum 2,0 linear (rund +6 dB).
pub const LANE_MASTER_MAX_DB: f32 = 6.020_6;

/// Was eine Lane des Plans steuert, schon auf den Index der Plan Spur aufgeloest.
///
/// Die Einheit der Punkt Werte (`PlanPoint::value`) hangt vom Ziel ab, siehe die Varianten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanTarget {
    /// Pegel der Plan Spur. Die Werte der Lane sind **Dezibel** ([`LANE_SILENT_DB`] bis
    /// [`LANE_MAX_DB`]), die Engine blendet also linear in dB. Sie ersetzen `PlanTrack::gain`.
    TrackVolume(usize),
    /// Pan der Plan Spur, Werte von -1.0 links bis 1.0 rechts. Sie ersetzen `PlanTrack::pan`.
    TrackPan(usize),
    /// Mute der Plan Spur, Stufen: Werte 0.0 (hoerbar) und 1.0 (stumm), ab 0.5 ist die Spur
    /// stumm. Die Engine teilt das Stueck an der Stufe. Sie ersetzen `PlanTrack::mute`. Der Plan
    /// Bau setzt die Kurve der Punkte auf `Hold`.
    TrackMute(usize),
    /// Pegel des Sends auf dem Platz `slot` (0 bis [`MAX_SENDS`]) der Plan Spur. Die Werte sind
    /// **Dezibel** wie bei [`PlanTarget::TrackVolume`]. Sie ersetzen `PlanSend::level`, ein Send
    /// ohne Ziel bleibt still, ein stummer Send (Pegel 0 im Plan) bekommt keine Lane vom Plan Bau.
    Send { track: usize, slot: u8 },
    /// Master Lautstaerke, Werte in **Dezibel** ([`LANE_SILENT_DB`] bis [`LANE_MASTER_MAX_DB`]).
    /// Sie **multiplizieren** die feste Master Stufe der Engine (0,8 ohne `Command::SetMaster`).
    /// Die Bruecke steht dann auf 1,0 (ADR 0040, Schritt 4), eine Lane bei 0 dB klingt wie der
    /// Fader bei 0 dB. Bei Override gilt statt der Lane der Fader der Oberflaeche
    /// (`Command::SetMasterLive`).
    MasterVolume,
    /// Parameter `param` im Insert Platz `slot` der Plan Spur. Die Werte sind **normalisiert**
    /// (0 bis 1), die Engine bildet sie mit der [`ParamScale`] der Lane auf den Wert des Effekts
    /// ab. Gilt nur, solange im Platz ein Effekt der Art `kind` steckt.
    Insert {
        track: usize,
        slot: u8,
        param: u8,
        kind: InsertKind,
    },
    /// Wie [`PlanTarget::Insert`], im Insert Platz des Masters.
    MasterInsert {
        slot: u8,
        param: u8,
        kind: InsertKind,
    },
    /// Parameter `param` der fremden Instanz (Plugin) im Insert Platz `slot` der Plan Spur. Die
    /// Werte sind normalisiert und bleiben es, den Bereich kennt nur das Plugin. Die Kennung
    /// vergibt das Plugin. Steckt im Platz keine fremde Instanz, ist die Lane ohne Wirkung.
    External { track: usize, slot: u8, param: u32 },
    /// Wie [`PlanTarget::External`], im Insert Platz des Masters.
    MasterExternal { slot: u8, param: u32 },
}

impl PlanTarget {
    /// Index der Plan Spur, `None` bei den Master Zielen.
    pub fn track(self) -> Option<usize> {
        match self {
            Self::TrackVolume(t)
            | Self::TrackPan(t)
            | Self::TrackMute(t)
            | Self::Send { track: t, .. }
            | Self::Insert { track: t, .. }
            | Self::External { track: t, .. } => Some(t),
            Self::MasterVolume | Self::MasterInsert { .. } | Self::MasterExternal { .. } => None,
        }
    }

    /// Ob die Lane eine Stufen Lane ist: jeder Punkt ist eine Stufe (Mute).
    pub(crate) fn is_step(self) -> bool {
        matches!(self, Self::TrackMute(_))
    }

    /// Ob das Ziel in sich stimmig ist: Platz, Parameter und Art passen zusammen.
    fn is_valid(self) -> bool {
        match self {
            Self::Send { slot, .. } => usize::from(slot) < MAX_SENDS,
            Self::Insert {
                slot, param, kind, ..
            }
            | Self::MasterInsert { slot, param, kind } => {
                usize::from(slot) < INSERT_SLOTS && param < kind.param_count()
            }
            Self::External { slot, .. } | Self::MasterExternal { slot, .. } => {
                usize::from(slot) < INSERT_SLOTS
            }
            _ => true,
        }
    }

    /// Bereich der Werte in der Einheit des Ziels.
    fn range(self) -> (f32, f32) {
        match self {
            Self::TrackVolume(_) | Self::Send { .. } => (LANE_SILENT_DB, LANE_MAX_DB),
            Self::TrackPan(_) => (-1.0, 1.0),
            Self::MasterVolume => (LANE_SILENT_DB, LANE_MASTER_MAX_DB),
            Self::TrackMute(_)
            | Self::Insert { .. }
            | Self::MasterInsert { .. }
            | Self::External { .. }
            | Self::MasterExternal { .. } => (0.0, 1.0),
        }
    }
}

/// Abbildung eines normalisierten Lane Werts (0 bis 1) auf den Wert eines Effekt Parameters.
///
/// Der Plan Bau legt den `ParamDescriptor` des Parameters an (`denormalize`), die Engine ruft
/// ihn im Audio Thread nur lesend auf: reine Rechnung, keine Allokation. `offset` ist die
/// Verschiebung einer logarithmischen Kennlinie, deren Minimum bei 0 oder darunter liegt (der
/// Descriptor kennt nur `min > 0`): der Descriptor deckt dann `min + offset` bis `max + offset`
/// ab, die Engine zieht `offset` wieder ab.
#[derive(Debug, Clone, PartialEq)]
pub struct ParamScale {
    descriptor: Arc<ParamDescriptor>,
    offset: f32,
}

impl ParamScale {
    pub fn new(descriptor: Arc<ParamDescriptor>, offset: f32) -> Self {
        Self { descriptor, offset }
    }

    /// Wert des Parameters zum normalisierten Wert `norm`. Nicht endliche Werte geben den
    /// Standardwert des Descriptors (abzueglich `offset`).
    pub fn value(&self, norm: f32) -> f32 {
        self.descriptor.denormalize(norm) - self.offset
    }
}

/// Ein Punkt einer Lane des Plans.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanPoint {
    /// Sample auf der Zeitleiste (Tick ueber die Tempo Tabelle umgerechnet).
    pub sample: u64,
    /// Wert in der Einheit des Ziels (bei Inserts normalisiert), siehe [`PlanTarget`].
    pub value: f32,
    /// Verlauf von diesem Punkt zum naechsten, dieselben Formeln wie im Modell
    /// (`PointCurve::shape`).
    pub curve: PointCurve,
}

/// Eine Automation Lane des Plans: unveraenderliche Tabelle, die der Audio Thread nur liest.
///
/// Eine Lane mit Punkten ersetzt den konstanten Wert der Spur, eine ohne Punkte aendert nichts.
/// [`Plan::normalize`] sortiert die Punkte nach Sample (am selben Sample gewinnt der letzte),
/// begrenzt die Werte und verwirft nicht endliche.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanLane {
    /// Kennung der Lane im Modell (`LaneId`). Die Engine ordnet damit den Override einer Lane zu
    /// (`Command::SetLaneOverride`), er ueberlebt also einen Wechsel des Plans.
    pub id: u32,
    pub target: PlanTarget,
    pub points: Box<[PlanPoint]>,
    /// Abbildung auf den Parameter, nur bei Insert Zielen. Fehlt sie dort, ist die Lane wirkungslos.
    pub scale: Option<ParamScale>,
}

/// Kurvenform einer Blende des Plans (spiegelt `rustdaw_model::FadeCurve`, damit der Plan kein
/// Modell Typ ist, anders als `PlanPoint::curve`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FadeShape {
    /// Gerade Linie von 0 nach 1.
    #[default]
    Linear,
    /// Viertelsinus, haelt die Leistung bei Ueberblendungen gleich.
    EqualPower,
}

/// Ein und Ausblendung eines Audio Bereichs, in Samples relativ zum Bereichsbeginn.
///
/// Der Gain ist eine reine Funktion der Position im Bereich ([`RegionFade::gain`]), die Engine
/// rechnet ihn fuer jedes Sample einzeln: keine Blockgrenzen, kein Zustand, keine Allokation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RegionFade {
    /// Laenge der Einblendung ab dem ersten Sample, 0 heisst keine.
    pub in_len: u64,
    /// Laenge der Ausblendung, 0 heisst keine.
    pub out_len: u64,
    /// Erstes Sample der Ausblendung relativ zum Bereichsbeginn. Der Plan Bau setzt es aus dem
    /// Ende des Clips, auch wenn das Material frueher endet.
    pub out_from: u64,
    /// Kurvenform beider Blenden.
    pub shape: FadeShape,
}

impl RegionFade {
    /// Keine Blenden.
    pub const NONE: Self = Self {
        in_len: 0,
        out_len: 0,
        out_from: 0,
        shape: FadeShape::Linear,
    };

    /// Ob es nichts zu rechnen gibt.
    #[must_use]
    pub fn is_none(&self) -> bool {
        self.in_len == 0 && self.out_len == 0
    }

    /// Gain am Sample `p` (relativ zum Bereichsbeginn), 0 bis 1. Die Einblendung beginnt mit 0
    /// am ersten Sample, die Ausblendung mit 1 an `out_from`. Keine Panics, auch bei
    /// unstimmigen Werten.
    #[must_use]
    pub fn gain(&self, p: u64) -> f32 {
        let mut g = 1.0;
        if p < self.in_len {
            g *= self.shape.apply(p as f32 / self.in_len as f32);
        }
        if self.out_len > 0 && p >= self.out_from {
            let q = p - self.out_from;
            if q >= self.out_len {
                return 0.0;
            }
            g *= self.shape.apply(1.0 - q as f32 / self.out_len as f32);
        }
        g
    }
}

impl FadeShape {
    /// Kurve fuer `x` in 0 bis 1: 0 bleibt 0, 1 bleibt 1.
    fn apply(self, x: f32) -> f32 {
        match self {
            Self::Linear => x,
            Self::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
        }
    }
}

/// Ein Audio Bereich auf der Zeitleiste, alle Zeiten in Samples der Engine Rate.
#[derive(Debug, Clone)]
pub struct AudioRegion {
    /// Erstes Sample des Bereichs auf der Zeitleiste.
    pub start_sample: u64,
    /// Laenge auf der Zeitleiste.
    pub len_samples: u64,
    /// Erstes Sample der Quelle, das am Beginn erklingt.
    pub source_offset_samples: u64,
    /// Linear, aus `gain_db` des Clips.
    pub gain: f32,
    /// Ein und Ausblendung des Clips, sample genau pro Frame angewendet.
    pub fade: RegionFade,
    /// Index in `Plan::tracks`.
    pub track: usize,
    pub audio: Arc<ClipAudio>,
    /// Index der [`StreamCell`] dieses Bereichs in `Plan::streams`, wenn `audio` gestreamt wird.
    /// [`Plan::normalize`] setzt ihn nach dem Sortieren der Zellen (ADR 0026, Nachtrag "Zelle
    /// ohne Suche"), der Audio Thread greift damit direkt zu statt die Zelle ueber die Kennung
    /// zu suchen. Wer ihn selbst baut, setzt `None`. `None`, ein Index ausser Reichweite und eine
    /// Zelle mit anderer Kennung heissen alle: keine Zelle, der Bereich schweigt.
    pub stream_slot: Option<u32>,
}

/// Die Zelle von `region` in `streams` (`Plan::streams`) ueber `AudioRegion::stream_slot`, ohne
/// Suche. Nur fuer gestreamte Bereiche; `None`, wenn es keine Zelle gibt, der Index ausser
/// Reichweite liegt oder die Zelle dort eine andere Kennung hat (ein Plan, der `normalize`
/// umgeht): nie ein Panic, nie eine fremde Zelle.
pub(crate) fn stream_cell<'a>(
    streams: &'a mut [StreamCell],
    region: &AudioRegion,
) -> Option<&'a mut StreamCell> {
    let id = region.audio.stream_id()?;
    streams
        .get_mut(region.stream_slot? as usize)
        .filter(|c| c.id() == id)
}

/// Noten Ereignis eines MIDI oder Pattern Clips (ADR 0019 Schritt 6), in Samples der Engine Rate.
///
/// Die Engine spielt es sample genau ueber das eingebaute Instrument der Plan Spur `track`
/// (siehe `PLAN_NOTE_TRACKS`). Ein Plan mit Noten schaltet das Testmuster stumm.
/// [`Plan::normalize`] macht Ein und Aus stimmig, ein Ein ohne Aus haengt also nie.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoteEvent {
    /// Sample auf der Zeitleiste, an dem das Ereignis greift.
    pub sample: u64,
    /// `true` Note an, `false` Note aus.
    pub on: bool,
    /// MIDI Tonhoehe 0 bis 127, 60 ist das mittlere C.
    pub pitch: u8,
    /// Anschlag 0 bis 1, beim Aus ohne Wirkung.
    pub velocity: f32,
    /// Index in `Plan::tracks`.
    pub track: usize,
}

/// Der Wiedergabeplan.
#[derive(Debug, Default)]
pub struct Plan {
    /// Kennung, zaehlt in der app hoch. 0 heisst in der Positionsmeldung "kein Plan".
    pub id: u32,
    /// Rate, fuer die die Samples gelten. Weicht sie von der Engine ab, bleiben die Bereiche still.
    pub sample_rate: u32,
    pub tempo: TempoTable,
    pub tracks: Vec<PlanTrack>,
    /// Nach `start_sample` sortiert (sorgt [`Plan::normalize`] fuer).
    pub regions: Vec<AudioRegion>,
    /// Nach `sample` sortiert, am selben Sample Aus vor Ein (sorgt [`Plan::normalize`] fuer).
    pub notes: Vec<NoteEvent>,
    /// Klicks des Metronoms, nach `start_sample` sortiert (sorgt [`Plan::normalize`] fuer).
    /// Sie gehen ohne Spur, Fader, Mute, Solo und Inserts hinter Master Kette und Master Abgriff
    /// direkt auf den Ausgang (die Lautheit misst sie nicht), `AudioRegion::track` ist ohne Wirkung. Die Quellen sind die kurzen Klick Puffer, die die
    /// app einmal baut und die sich alle Klicks teilen.
    pub clicks: Vec<AudioRegion>,
    /// Vorzaehler: Klicks relativ zum Beginn des Vorzaehlers, nach `start_sample` sortiert (sorgt
    /// [`Plan::normalize`] fuer). Startet die Wiedergabe aus dem Stand, spielt die Engine zuerst
    /// `count_in_frames` Frames nur diese Klicks, die Position steht dabei still, Bereiche und
    /// Noten schweigen. Leer oder 0 Frames: kein Vorzaehler.
    pub count_in: Vec<AudioRegion>,
    /// Laenge des Vorzaehlers in Frames, hoechstens [`MAX_COUNT_IN_SECONDS`] Sekunden (sorgt [`Plan::normalize`] fuer).
    pub count_in_frames: u64,
    /// Die Stroeme der gestreamten Bereiche (`ClipAudio::streamed`), je Bereich einer. Sie
    /// gehoeren dem Plan und damit dem Audio Thread. Ein neuer Plan uebernimmt die laufenden
    /// Stroeme des alten, die dieselbe Datei und denselben Offset haben (`StreamKey`), so
    /// entsteht bei einer Bearbeitung keine Luecke. Ohne Gegenstueck wird ein Strom beim Tausch
    /// auf seinen Offset gestellt. [`Plan::normalize`] sortiert die Liste nach Schluessel.
    pub streams: Vec<StreamCell>,
    /// Schleife `(start, ende)` in Samples, `ende` ausgeschlossen.
    pub loop_range: Option<(u64, u64)>,
    /// Songende in Samples: das Ende des letzten Clips ueber alle Spuren. Laeuft die Wiedergabe
    /// ohne Schleife darueber, springt sie an den Songanfang und spielt weiter. `None` (leerer
    /// Song) laesst die Position weiterlaufen.
    pub song_end: Option<u64>,
    /// Reihenfolge, in der die Busse der Spuren bis `PLAN_MIX_TRACKS` ueber ihre Fader laufen:
    /// jede Spur vor dem Bus, in den sie ausgibt, sonst nach Index (aus `graph::Graph`). Berechnet
    /// [`Plan::normalize`] auf der Sendeseite, die Engine rechnet nichts davon im Audio Thread.
    pub mix_order: Vec<usize>,
    /// Automation Lanes (ADR 0040) fuer Pegel, Pan, Mute, Sends, Master und Insert Parameter,
    /// hoechstens [`PLAN_MAX_LANES`]. Pro Ziel gilt die erste Lane (sorgt [`Plan::normalize`]
    /// fuer).
    pub lanes: Vec<PlanLane>,
    /// Sidechain Quellen, je Platz eine, nach Spur sortiert (sorgt [`Plan::normalize`] fuer).
    pub keys: Vec<PlanKey>,
    /// Weitere Ausgaenge von Plugins, nach Spur sortiert (sorgt [`Plan::normalize`] fuer).
    pub taps: Vec<PlanTap>,
    /// Noten der Spuren fuer Effekte, die ihnen folgen (ADR 0075), unabhaengig von Mute und
    /// Instrument. Nach Kennung sortiert, je Kennung einer (sorgt [`Plan::normalize`] fuer).
    pub guides: Vec<Guide>,
    /// Samples der Sampler, Index wie [`Plan::tracks`], fehlende Eintraege sind `None`. Beim Tausch
    /// nimmt die Engine sie heraus und legt die alten hinein, so gibt sie der Aufraeumer frei.
    pub samples: Vec<Option<Arc<Sample>>>,
}

impl Plan {
    /// Ein leerer Plan: konstantes Standardtempo, keine Spuren, keine Bereiche.
    pub fn new(id: u32, sample_rate: u32) -> Self {
        Self {
            id,
            sample_rate,
            ..Self::default()
        }
    }

    /// Macht den Plan stimmig, ohne zu paniken. Laeuft in `set_plan` vor dem Senden.
    ///
    /// * Pegel und Pan von Spuren und Bereichen: nicht endlich wird 0, sonst begrenzt auf
    ///   `0..=MAX_TRACK_GAIN`, `0..=MAX_REGION_GAIN` und `-1..=1`.
    /// * Bereiche ohne Laenge oder mit unbekannter Spur fallen weg, ein Ende hinter `u64::MAX`
    ///   wird gekuerzt, danach stabil nach Beginn sortiert.
    /// * Noten mit unbekannter Spur, Tonhoehe ueber 127 oder einem Ein bei `u64::MAX` fallen
    ///   weg, der Anschlag wird auf `0..=1` begrenzt. Ein Aus gehoert in Eingangsreihenfolge zum
    ///   letzten offenen Ein derselben Spur und Tonhoehe, liegt es auf demselben Sample (Note
    ///   ohne Laenge), rueckt es ein Sample nach hinten. Sortiert nach Sample, am selben Sample Aus
    ///   vor Ein. Ein Ein auf eine klingende Note derselben Spur und Tonhoehe beendet sie dort,
    ///   ein Aus ohne Ein faellt weg, ein Ein ohne Aus endet mit dem Inhalt des Plans (letztes
    ///   Ende eines Bereichs oder letzte Note), mindestens ein Sample nach seinem Beginn.
    /// * Eine Schleife ohne Laenge (`start >= ende`) faellt weg, ebenso ein Songende bei 0.
    /// * Eine Insert Kette ab `PLAN_MIX_TRACKS` faellt weg, ebenso jede Kette, die schon eine
    ///   Spur davor nimmt, und jede Kette einer Spur ab Index `PLAN_MIX_TRACKS` (ohne Bus).
    /// * Ein Ausgang auf die Spur selbst, auf eine unbekannte Spur, auf eine Spur ab
    ///   `PLAN_MIX_TRACKS` und jeder Ausgang einer Spur ab `PLAN_MIX_TRACKS` faellt weg (die Spur
    ///   geht in die Summe). Ein Kreis bricht an der ersten Spur (nach Index), die ihn schliesst.
    ///   Danach steht in `mix_order` jede Spur bis `PLAN_MIX_TRACKS` vor dem Bus, in den sie
    ///   ausgibt, bei gleicher Tiefe nach Index.
    ///
    /// * Ein Schluessel oder Abgriff mit unbekannter Spur, unbekanntem Platz, auf die Spur selbst
    ///   oder in einem Kreis faellt weg, ebenso alles ueber [`PLAN_MAX_CABLES`].
    ///
    /// Die Tempo Tabelle ist schon durch ihren Bau stimmig.
    pub fn normalize(&mut self) {
        let mut taken = [false; PLAN_MIX_TRACKS];
        for (i, t) in self.tracks.iter_mut().enumerate() {
            t.gain = finite_clamp(t.gain, 0.0, MAX_TRACK_GAIN);
            t.pan = finite_clamp(t.pan, -1.0, 1.0);
            // Nur Spuren mit Bus haben eine Kette, jede Kette hoechstens einmal, die erste Spur
            // gewinnt.
            t.inserts = t.inserts.filter(|&c| {
                i < PLAN_MIX_TRACKS
                    && taken
                        .get_mut(c)
                        .is_some_and(|seen| !std::mem::replace(seen, true))
            });
        }
        self.normalize_routes();
        let tracks = self.tracks.len();
        self.regions
            .retain(|r| r.len_samples > 0 && r.track < tracks);
        for r in &mut self.regions {
            r.len_samples = r.len_samples.min(u64::MAX - r.start_sample);
            r.gain = finite_clamp(r.gain, 0.0, MAX_REGION_GAIN);
        }
        self.regions.retain(|r| r.len_samples > 0);
        self.regions.sort_by_key(|r| r.start_sample);
        // Die Stroeme nach Schluessel, stabil: die Uebergabe an den naechsten Plan ordnet beide
        // Listen dann in einem Durchgang zu (`hand_over_streams`).
        self.streams.sort_by_key(StreamCell::key);
        self.assign_stream_slots();
        // Klicks haben keine Spur, sonst gilt dasselbe wie fuer Bereiche.
        for c in &mut self.clicks {
            c.len_samples = c.len_samples.min(MAX_CLICK_FRAMES);
            c.gain = finite_clamp(c.gain, 0.0, MAX_REGION_GAIN);
        }
        self.clicks.retain(|c| c.len_samples > 0);
        self.clicks.sort_by_key(|c| c.start_sample);
        // Der Vorzaehler ist hoechstens `MAX_COUNT_IN_SECONDS` lang, Klicks dahinter fallen weg.
        self.count_in_frames = self
            .count_in_frames
            .min(u64::from(self.sample_rate) * MAX_COUNT_IN_SECONDS);
        let frames = self.count_in_frames;
        for c in &mut self.count_in {
            c.len_samples = c.len_samples.min(MAX_CLICK_FRAMES);
            c.gain = finite_clamp(c.gain, 0.0, MAX_REGION_GAIN);
        }
        self.count_in
            .retain(|c| c.len_samples > 0 && c.start_sample < frames);
        self.count_in.sort_by_key(|c| c.start_sample);
        self.normalize_notes();
        for g in &mut self.guides {
            g.steps.sort_by_key(|s| s.at);
        }
        self.guides.sort_by_key(|g| g.id);
        self.guides.dedup_by_key(|g| g.id);
        self.normalize_lanes();
        self.loop_range = self.loop_range.filter(|&(start, end)| start < end);
        self.song_end = self.song_end.filter(|&end| end > 0);
    }

    /// Legt in jedem gestreamten Bereich den Index seiner Zelle in `streams` ab
    /// (`AudioRegion::stream_slot`), alle anderen bekommen `None`. Steuerseite, darf allozieren.
    /// Haben mehrere Zellen dieselbe Kennung, gilt die erste in der Liste. Muss nach dem
    /// Sortieren von `streams` laufen, denn der Index gilt fuer die sortierte Liste.
    fn assign_stream_slots(&mut self) {
        let mut ids: Vec<(u64, u32)> = self
            .streams
            .iter()
            .enumerate()
            .filter_map(|(i, c)| Some((c.id(), u32::try_from(i).ok()?)))
            .collect();
        ids.sort_unstable();
        for r in &mut self.regions {
            r.stream_slot = r.audio.stream_id().and_then(|id| {
                let at = ids.partition_point(|&(i, _)| i < id);
                ids.get(at)
                    .filter(|&&(i, _)| i == id)
                    .map(|&(_, slot)| slot)
            });
        }
    }

    /// Lanes stimmig machen, siehe [`Plan::normalize`]: Lanes auf eine Spur, die es nicht gibt
    /// oder die keinen Bus hat (ab `PLAN_MIX_TRACKS`), fallen weg, ebenso Lanes auf einen Send
    /// Platz oder Insert Platz ausserhalb, einen Parameter jenseits der Art, Insert Lanes ohne
    /// [`ParamScale`], Lanes ohne brauchbaren Punkt und jede weitere Lane auf dasselbe Ziel. Punkte mit nicht endlichem Wert fallen weg,
    /// die Werte werden auf den Bereich des Ziels begrenzt, die Punkte stabil nach Sample
    /// sortiert, bei gleichem Sample gewinnt der letzte. Mehr als [`PLAN_MAX_LANES`] Lanes werden
    /// gekuerzt.
    fn normalize_lanes(&mut self) {
        let mixed = self.tracks.len().min(PLAN_MIX_TRACKS);
        let mut taken: Vec<PlanTarget> = Vec::with_capacity(self.lanes.len().min(PLAN_MAX_LANES));
        self.lanes.retain_mut(|lane| {
            let on_missing = lane.target.track().is_some_and(|t| t >= mixed);
            let insert = matches!(
                lane.target,
                PlanTarget::Insert { .. } | PlanTarget::MasterInsert { .. }
            );
            if on_missing
                || !lane.target.is_valid()
                || insert != lane.scale.is_some()
                || taken.len() >= PLAN_MAX_LANES
            {
                return false;
            }
            let (lo, hi) = lane.target.range();
            let mut points: Vec<PlanPoint> = lane
                .points
                .iter()
                .filter(|p| p.value.is_finite())
                .map(|p| PlanPoint {
                    value: p.value.clamp(lo, hi),
                    ..*p
                })
                .collect();
            points.sort_by_key(|p| p.sample);
            let mut out: Vec<PlanPoint> = Vec::with_capacity(points.len());
            for p in points {
                match out.last_mut() {
                    Some(last) if last.sample == p.sample => *last = p,
                    _ => out.push(p),
                }
            }
            if out.is_empty() || taken.contains(&lane.target) {
                return false;
            }
            lane.points = out.into_boxed_slice();
            taken.push(lane.target);
            true
        });
    }

    /// Ausgaenge stimmig machen und die Reihenfolge der Busse berechnen, siehe
    /// [`Plan::normalize`].
    fn normalize_routes(&mut self) {
        let mixed = self.tracks.len().min(PLAN_MIX_TRACKS);
        for (i, t) in self.tracks.iter_mut().enumerate() {
            t.output = t.output.filter(|&b| i < mixed && b < mixed && b != i);
            // Sends: Ziel muss eine andere Spur im Mixer sein, der Pegel wird begrenzt. Kreise
            // bricht `graph_order`.
            for slot in &mut t.sends {
                *slot = slot
                    .map(|s| PlanSend {
                        level: finite_clamp(s.level, 0.0, MAX_TRACK_GAIN),
                        pan: finite_clamp(s.pan, -1.0, 1.0),
                        ..s
                    })
                    .filter(|s| i < mixed && s.target < mixed && s.target != i);
            }
        }
        // Kreise brechen: folgt man den Ausgaengen ab dem Ziel und kommt wieder an, faellt der
        // Ausgang dieser Spur weg. Mehr Schritte als Spuren gibt es nur in einem Kreis, der die
        // Spur nicht enthaelt, er bricht, wenn seine erste Spur an der Reihe ist.
        for i in 0..mixed {
            let mut next = self.tracks.get(i).and_then(|t| t.output);
            for _ in 0..mixed {
                let Some(b) = next else { break };
                if b == i {
                    if let Some(t) = self.tracks.get_mut(i) {
                        t.output = None;
                    }
                    break;
                }
                next = self.tracks.get(b).and_then(|t| t.output);
            }
        }
        // Reihenfolge aus dem Graphen (ADR 0021, Nachtrag "Graph im Plan"): ein Knoten je Spur in
        // Indexreihenfolge, eine Kante von jeder Spur in ihren Bus. Kahn mit kleinster Kennung
        // zuerst liefert jede Spur vor ihrem Bus, bei Gleichstand nach Index. Gebaut wird hier,
        // auf der Sendeseite, der Audio Thread liest nur das fertige Ergebnis.
        let track = |i: usize| i < mixed;
        let slot = |s: usize| s < INSERT_SLOTS;
        self.taps.retain(|t| {
            track(t.track)
                && track(t.target)
                && t.track != t.target
                && slot(t.slot)
                && t.output < PLUGIN_TAPS
        });
        self.taps
            .sort_by_key(|t| (t.track, t.slot, t.output, t.target));
        self.taps.dedup();
        self.taps.truncate(PLAN_MAX_CABLES);
        self.keys
            .retain(|k| track(k.track) && track(k.source) && k.track != k.source && slot(k.slot));
        self.keys.sort_by_key(|k| (k.track, k.slot));
        self.mix_order = self.graph_order(mixed).unwrap_or_default();
    }

    /// Reihenfolge der ersten `mixed` Spuren aus dem Routing Graphen. `None`, wenn der Graph
    /// nicht entsteht (kann nicht vorkommen, die Kreise sind gebrochen). Dann bleibt `mix_order`
    /// leer, die Engine mischt nach Index und ohne Ausgaenge, statt etwas Falsches zu tun.
    fn graph_order(&mut self, mixed: usize) -> Option<Vec<usize>> {
        let mut graph = Graph::new();
        let ids: Vec<NodeId> = (0..mixed)
            .map(|_| graph.add_node(Ports::EFFECT))
            .collect::<Result<_, _>>()
            .ok()?;
        for (i, t) in self.tracks.iter().take(mixed).enumerate() {
            if let Some(b) = t.output {
                graph
                    .add_edge(Edge::main(*ids.get(i)?, *ids.get(b)?))
                    .ok()?;
            }
        }
        // Send Kanten (ADR 0046): jede Quelle vor ihrem Ziel. Sie kommen nach den Ausgaengen, ein
        // Send, der einen Kreis schliessen wuerde (Ziel erreicht die Quelle ueber Ausgaenge oder
        // frueher aufgenommene Sends), faellt weg. Mit "nur Audio und MIDI senden an Busse, Busse
        // senden nie" (so baut es die app) kommt das nicht vor, die Engine verlaesst sich aber
        // nicht darauf. Eine doppelte Kante (zweiter Send auf dasselbe Ziel, Send auf den Ausgang)
        // ist kein Fehler, der Send bleibt.
        for (i, t) in self.tracks.iter_mut().take(mixed).enumerate() {
            let Some(&from) = ids.get(i) else { continue };
            for slot in &mut t.sends {
                let Some(s) = *slot else { continue };
                let Some(&to) = ids.get(s.target) else {
                    *slot = None;
                    continue;
                };
                if matches!(
                    graph.add_edge(Edge::main(from, to)),
                    Err(GraphError::Cycle { .. } | GraphError::UnknownNode(_))
                ) {
                    *slot = None;
                }
            }
        }
        // Abgriffe und Schluessel genauso: Quelle vor Ziel, ein Kreis faellt weg.
        let mut connect = |from: usize, to: usize| {
            let (Some(&from), Some(&to)) = (ids.get(from), ids.get(to)) else {
                return false;
            };
            !matches!(
                graph.add_edge(Edge::main(from, to)),
                Err(GraphError::Cycle { .. } | GraphError::UnknownNode(_))
            )
        };
        self.taps.retain(|t| connect(t.track, t.target));
        // Je Platz gilt die erste Quelle ohne Kreis.
        let mut last = None;
        let mut left = PLAN_MAX_CABLES;
        self.keys.retain(|k| {
            let place = Some((k.track, k.slot));
            let keep = left > 0 && last != place && connect(k.source, k.track);
            if keep {
                last = place;
                left -= 1;
            }
            keep
        });
        let order = graph.topological_order().ok()?;
        order
            .into_iter()
            .map(|n| ids.iter().position(|&id| id == n))
            .collect()
    }

    /// Noten stimmig machen, damit die Engine nie eine haengende Note bekommt.
    ///
    /// Danach gilt fuer jede Spur und Tonhoehe: Ein und Aus wechseln sich ab, beginnend mit Ein,
    /// und jedes Ein hat ein spaeteres Aus. Am selben Sample kommt Aus vor Ein.
    fn normalize_notes(&mut self) {
        let tracks = self.tracks.len();
        self.notes.retain(|n| {
            n.track < tracks && n.pitch <= MAX_PITCH && !(n.on && n.sample == u64::MAX)
        });
        for n in &mut self.notes {
            n.velocity = finite_clamp(n.velocity, 0.0, 1.0);
        }
        // Noten ohne Laenge: in Eingangsreihenfolge gehoert ein Aus zum letzten offenen Ein
        // derselben Spur und Tonhoehe. Liegen beide auf demselben Sample, rueckt das Aus ein
        // Sample nach hinten, sonst kaeme es beim Sortieren vor sein Ein und das Ein hinge.
        let mut open: BTreeMap<(usize, u8), Vec<u64>> = BTreeMap::new();
        for n in &mut self.notes {
            let stack = open.entry((n.track, n.pitch)).or_default();
            if n.on {
                stack.push(n.sample);
            } else if stack.pop() == Some(n.sample) {
                // Ein bei `u64::MAX` ist oben schon weg, das Aus laeuft also nicht ueber.
                n.sample = n.sample.saturating_add(1);
            }
        }
        // Stabil, `false < true`: am selben Sample das Aus vor dem Ein.
        self.notes.sort_by_key(|n| (n.sample, n.on));

        let end = self
            .regions
            .iter()
            .map(|r| r.start_sample.saturating_add(r.len_samples))
            .chain(self.notes.iter().map(|n| n.sample))
            .max()
            .unwrap_or(0);
        // Gehaltene Noten je Spur und Tonhoehe, mit dem Sample des Ein.
        let mut held: BTreeMap<(usize, u8), u64> = BTreeMap::new();
        let mut out = Vec::with_capacity(self.notes.len() + 16);
        for n in self.notes.drain(..) {
            let key = (n.track, n.pitch);
            match (n.on, held.contains_key(&key)) {
                // Ein auf eine klingende Note: die alte endet hier.
                (true, true) => out.push(NoteEvent {
                    on: false,
                    velocity: 0.0,
                    ..n
                }),
                // Aus ohne Ein: wirkungslos, faellt weg.
                (false, false) => continue,
                _ => {}
            }
            if n.on {
                held.insert(key, n.sample);
            } else {
                held.remove(&key);
            }
            out.push(n);
        }
        // Ein ohne Aus endet mit dem Inhalt des Plans, mindestens ein Sample nach dem Beginn.
        for ((track, pitch), start) in held {
            out.push(NoteEvent {
                sample: end.max(start + 1),
                on: false,
                pitch,
                velocity: 0.0,
                track,
            });
        }
        out.sort_by_key(|n| (n.sample, n.on));
        self.notes = out;
    }

    /// Ob der Plan Bereiche, Noten oder Klicks hat. Nur ohne Inhalt spielt das Testmuster.
    pub fn has_content(&self) -> bool {
        !self.regions.is_empty() || !self.notes.is_empty() || !self.clicks.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(tick: u64, sample: u64, spt: f64) -> TempoSegment {
        TempoSegment {
            tick,
            sample,
            samples_per_tick: spt,
        }
    }

    #[test]
    fn clip_audio_trims_to_the_shorter_channel_and_doubles_mono() {
        let a = ClipAudio::new(vec![1.0, 2.0, 3.0], vec![4.0, 5.0]);
        assert_eq!(a.len(), 2);
        assert_eq!(a.left(), &[1.0, 2.0]);
        assert_eq!(a.right(), &[4.0, 5.0]);
        let m = ClipAudio::mono(vec![0.5, 0.25]);
        assert_eq!(m.left(), m.right());
        assert_eq!(m.len(), 2);
        assert!(ClipAudio::new(vec![], vec![1.0]).is_empty());
    }

    #[test]
    fn constant_table_converts_both_ways() {
        let t = TempoTable::constant(25.0);
        assert_eq!(t.tick_to_sample(0), 0);
        assert_eq!(t.tick_to_sample(960), 24_000);
        assert_eq!(t.sample_to_tick(24_000), 960);
        assert_eq!(t.sample_to_tick(24_024), 960);
        assert_eq!(t.sample_to_tick(24_025), 961);
    }

    #[test]
    fn from_bpm_builds_segments_with_tempo_changes() {
        // 120 BPM, ab Takt 2 (Tick 3840 bei 960 PPQ) 60 BPM, ab Tick 7680 240 BPM.
        let t = TempoTable::from_bpm(48_000, 960, &[(0, 120.0), (3840, 60.0), (7680, 240.0)]);
        assert_eq!(
            t.segments(),
            &[
                seg(0, 0, 25.0),
                seg(3840, 96_000, 50.0),
                seg(7680, 288_000, 12.5)
            ]
        );
        assert_eq!(t.tick_to_sample(4800), 96_000 + 48_000);
        assert_eq!(t.tick_to_sample(7680 + 960), 288_000 + 12_000);
        assert_eq!(t.sample_to_tick(96_000 + 48_000), 4800);
        assert_eq!(t.sample_to_tick(95_999), 3839);
        assert_eq!(t.sample_to_tick(300_000), 8640);
    }

    #[test]
    fn conversion_round_trips_and_stays_monotonic() {
        let t = TempoTable::from_bpm(44_100, 960, &[(0, 133.0), (1000, 71.5), (5000, 187.25)]);
        let mut last = 0;
        for tick in (0..20_000).step_by(7) {
            let s = t.tick_to_sample(tick);
            assert!(s >= last, "Tick {tick}");
            last = s;
            assert_eq!(t.sample_to_tick(s), tick, "Tick {tick} -> Sample {s}");
        }
        let mut last = 0;
        for sample in (0..1_000_000).step_by(997) {
            let tick = t.sample_to_tick(sample);
            assert!(tick >= last);
            last = tick;
            assert!(t.tick_to_sample(tick) <= sample);
        }
    }

    #[test]
    fn table_repairs_bad_input_without_panic() {
        // Leer: Standardtempo.
        assert_eq!(
            TempoTable::new(vec![]).segments(),
            &[seg(0, 0, DEFAULT_SAMPLES_PER_TICK)]
        );
        // Unsortiert, doppelter Tick (der letzte gilt), NaN und 0 fallen weg, kein Abschnitt bei 0.
        let t = TempoTable::new(vec![
            seg(2000, 40_000, 10.0),
            seg(1000, 20_000, f64::NAN),
            seg(1000, 30_000, 30.0),
            seg(500, 9_000, 0.0),
            seg(1000, 25_000, 20.0),
        ]);
        assert_eq!(
            t.segments(),
            &[
                seg(0, 0, 20.0),
                seg(1000, 25_000, 20.0),
                seg(2000, 40_000, 10.0)
            ]
        );
        // Samples, die rueckwaerts laufen, werden angehoben, damit die Umrechnung monoton bleibt.
        let t = TempoTable::new(vec![
            seg(0, 0, 10.0),
            seg(100, 500, 10.0),
            seg(200, 400, 10.0),
        ]);
        assert_eq!(t.segments()[2].sample, 500);
        // Riesige Werte saettigen.
        let t = TempoTable::constant(1.0e9);
        assert_eq!(t.tick_to_sample(u64::MAX), u64::MAX);
        assert_eq!(t.sample_to_tick(u64::MAX), (u64::MAX as f64 / 1.0e9) as u64);
        let t = TempoTable::from_bpm(0, 0, &[(0, f64::NAN)]);
        assert_eq!(t.segments(), &[seg(0, 0, DEFAULT_SAMPLES_PER_TICK)]);
    }

    #[test]
    fn region_fade_none_is_unity() {
        assert!(RegionFade::NONE.is_none());
        for p in [0, 1, 1000, u64::MAX] {
            assert_eq!(RegionFade::NONE.gain(p), 1.0);
        }
    }

    #[test]
    fn region_fade_linear_ramps_in_and_out() {
        let f = RegionFade {
            in_len: 100,
            out_len: 200,
            out_from: 800,
            shape: FadeShape::Linear,
        };
        assert_eq!(f.gain(0), 0.0);
        assert!((f.gain(50) - 0.5).abs() < 1e-6);
        assert_eq!(f.gain(100), 1.0);
        assert_eq!(f.gain(799), 1.0);
        assert_eq!(f.gain(800), 1.0);
        assert!((f.gain(900) - 0.5).abs() < 1e-6);
        assert!(f.gain(999) < 0.01);
        assert_eq!(f.gain(1000), 0.0);
        assert_eq!(f.gain(u64::MAX), 0.0);
    }

    #[test]
    fn region_fade_equal_power_keeps_power_across_a_crossfade() {
        let out = RegionFade {
            out_len: 1000,
            shape: FadeShape::EqualPower,
            ..RegionFade::NONE
        };
        let inn = RegionFade {
            in_len: 1000,
            shape: FadeShape::EqualPower,
            ..RegionFade::NONE
        };
        for p in 0..1000 {
            let (a, b) = (out.gain(p), inn.gain(p));
            assert!((a * a + b * b - 1.0).abs() < 1e-4, "{p}: {a} {b}");
        }
    }

    #[test]
    fn region_fade_survives_nonsense_values() {
        let f = RegionFade {
            in_len: u64::MAX,
            out_len: u64::MAX,
            out_from: u64::MAX,
            shape: FadeShape::EqualPower,
        };
        for p in [0, 1, u64::MAX - 1, u64::MAX] {
            let g = f.gain(p);
            assert!((0.0..=1.0).contains(&g), "{p}: {g}");
        }
    }

    fn region(start: u64, len: u64, track: usize, gain: f32) -> AudioRegion {
        AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: start,
            len_samples: len,
            source_offset_samples: 0,
            gain,
            track,
            audio: Arc::new(ClipAudio::mono(vec![0.5; 8])),
        }
    }

    #[test]
    fn normalize_keeps_each_insert_chain_once_and_only_on_tracks_with_a_bus() {
        let mut p = Plan::new(1, 48_000);
        let chain = |c| PlanTrack {
            inserts: c,
            ..PlanTrack::default()
        };
        p.tracks = vec![
            chain(Some(3)),
            chain(Some(3)),
            chain(Some(PLAN_MIX_TRACKS)),
            chain(None),
            chain(Some(0)),
        ];
        p.tracks.resize(PLAN_MIX_TRACKS + 1, PlanTrack::default());
        p.tracks[PLAN_MIX_TRACKS].inserts = Some(5);
        p.normalize();
        let got: Vec<_> = p.tracks.iter().map(|t| t.inserts).collect();
        assert_eq!(got[..5], [Some(3), None, None, None, Some(0)]);
        assert_eq!(got[PLAN_MIX_TRACKS], None, "ohne Bus keine Kette");
    }

    #[test]
    fn normalize_keeps_valid_outputs_and_drops_self_unknown_far_and_cyclic_ones() {
        let mut p = Plan::new(1, 48_000);
        let to = |o: Option<usize>| PlanTrack {
            output: o,
            ..PlanTrack::default()
        };
        p.tracks = vec![
            to(Some(3)),                    // 0 in den Bus 3
            to(Some(1)),                    // 1 auf sich selbst
            to(Some(PLAN_MIX_TRACKS + 40)), // 2 Ziel fehlt
            to(None),                       // 3 Bus auf den Master
            to(Some(5)),                    // 4 Kreis mit 5
            to(Some(4)),                    // 5 Kreis mit 4
            to(Some(PLAN_MIX_TRACKS)),      // 6 Ziel hinter dem Mixer
        ];
        p.tracks.resize(PLAN_MIX_TRACKS + 1, PlanTrack::default());
        p.tracks[PLAN_MIX_TRACKS].output = Some(3); // Spur hinter dem Mixer
        p.normalize();
        let got: Vec<_> = p.tracks.iter().map(|t| t.output).collect();
        assert_eq!(got[0], Some(3));
        assert_eq!(got[1..4], [None, None, None]);
        // Der Kreis bricht an der ersten Spur, die ihn schliesst, die andere Kante bleibt.
        assert_eq!(got[4..6], [None, Some(4)]);
        assert_eq!(got[6], None);
        assert_eq!(got[PLAN_MIX_TRACKS], None, "ohne Bus kein Ausgang");
    }

    #[test]
    fn mix_order_puts_every_track_before_its_bus() {
        let mut p = Plan::new(1, 48_000);
        let to = |o: Option<usize>| PlanTrack {
            output: o,
            ..PlanTrack::default()
        };
        // 0 -> 2 -> 1 -> Master, 3 -> 1, 4 direkt.
        p.tracks = vec![to(Some(2)), to(None), to(Some(1)), to(Some(1)), to(None)];
        p.normalize();
        assert_eq!(p.mix_order, vec![0, 2, 3, 1, 4]);
        // Ohne Ausgaenge ist es die Reihenfolge der Spuren, hoechstens bis zum Mixer.
        let mut flat = Plan::new(2, 48_000);
        flat.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS + 3];
        flat.normalize();
        assert_eq!(flat.mix_order, (0..PLAN_MIX_TRACKS).collect::<Vec<_>>());
        let mut empty = Plan::new(3, 48_000);
        empty.normalize();
        assert!(empty.mix_order.is_empty());
    }

    #[test]
    fn mix_order_respects_every_edge_for_random_routings() {
        // Zufaellige Verdrahtungen (Kreise inklusive, die `normalize` bricht): jede Spur steht
        // vor dem Bus, in den sie ausgibt, und jede Spur kommt genau einmal vor.
        let mut state = 0x9e37_79b9u32;
        let mut next = move || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 8) as usize
        };
        for round in 0..200 {
            let n = 1 + next() % 12;
            let mut p = Plan::new(round, 48_000);
            p.tracks = (0..n)
                .map(|_| PlanTrack {
                    output: (next() % 3 != 0).then(|| next() % n),
                    ..PlanTrack::default()
                })
                .collect();
            p.normalize();
            let mut sorted = p.mix_order.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, (0..n).collect::<Vec<_>>());
            let pos = |t: usize| p.mix_order.iter().position(|&x| x == t).unwrap();
            for (i, t) in p.tracks.iter().enumerate() {
                if let Some(b) = t.output {
                    assert!(pos(i) < pos(b), "round {round}: {i} must run before {b}");
                }
            }
        }
    }

    fn send(target: usize, level: f32) -> Option<PlanSend> {
        Some(PlanSend {
            target,
            level,
            pre_fader: false,
            pan: 0.0,
        })
    }

    #[test]
    fn normalize_drops_sends_to_self_missing_far_and_cyclic_targets_and_clamps_levels() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS + 2];
        p.tracks[0].sends[0] = send(0, 1.0); // auf sich selbst
        p.tracks[0].sends[1] = send(PLAN_MIX_TRACKS, 1.0); // hinter dem Mixer
        p.tracks[0].sends[2] = send(999, 1.0); // fehlt
        p.tracks[0].sends[3] = send(1, 99.0); // gut, Pegel begrenzt
        p.tracks[0].sends[4] = send(1, f32::NAN); // gut, Pegel 0
        p.tracks[0].sends[5] = send(1, 0.5); // zweiter Send auf dasselbe Ziel
        p.tracks[PLAN_MIX_TRACKS + 1].sends[0] = send(1, 1.0); // Spur ohne Bus
        p.tracks[2].sends[0] = send(3, 1.0);
        p.tracks[3].output = Some(2); // 3 gibt in 2 aus: Send 2 -> 3 schliesst einen Kreis
        p.normalize();
        let s = |i: usize| p.tracks[i].sends.map(|s| s.map(|s| (s.target, s.level)));
        assert_eq!(s(0)[..3], [None, None, None]);
        assert_eq!(s(0)[3], Some((1, MAX_TRACK_GAIN)));
        assert_eq!(s(0)[4], Some((1, 0.0)));
        assert_eq!(s(0)[5], Some((1, 0.5)));
        assert_eq!(s(PLAN_MIX_TRACKS + 1)[0], None);
        assert_eq!(s(2)[0], None, "Kreis");
    }

    #[test]
    fn mix_order_puts_every_track_before_its_send_targets() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); 5];
        p.tracks[0].sends[0] = send(3, 1.0);
        p.tracks[1].sends[0] = send(0, 1.0); // 1 -> 0 -> 3
        p.tracks[3].output = Some(2); // 3 -> 2
        p.tracks[4].sends[0] = send(2, 1.0);
        p.normalize();
        let pos = |t: usize| p.mix_order.iter().position(|&x| x == t).unwrap();
        assert_eq!(p.mix_order.len(), 5);
        assert!(pos(1) < pos(0) && pos(0) < pos(3) && pos(3) < pos(2) && pos(4) < pos(2));
        assert_eq!(p.mix_order, vec![1, 0, 3, 4, 2]);
    }

    #[test]
    fn normalize_sorts_saturates_and_drops_unusable_parts() {
        let mut p = Plan::new(7, 48_000);
        p.tracks = vec![
            PlanTrack {
                gain: f32::NAN,
                pan: 3.0,
                ..PlanTrack::default()
            },
            PlanTrack {
                gain: 100.0,
                pan: f32::INFINITY,
                ..PlanTrack::default()
            },
        ];
        p.regions = vec![
            region(500, 10, 1, f32::NAN),
            region(100, 10, 0, -1.0),
            region(300, 0, 0, 1.0),              // leer
            region(200, 10, 2, 1.0),             // unbekannte Spur
            region(u64::MAX - 5, 100, 0, 100.0), // Ende laeuft ueber
        ];
        p.notes = vec![
            NoteEvent {
                sample: 9,
                on: true,
                pitch: 60,
                velocity: 1.0,
                track: 0,
            },
            NoteEvent {
                sample: 3,
                on: true,
                pitch: 60,
                velocity: 1.0,
                track: 0,
            },
        ];
        p.loop_range = Some((1000, 1000));
        p.normalize();

        assert_eq!(p.tracks[0].gain, 0.0);
        assert_eq!(p.tracks[0].pan, 1.0);
        assert_eq!(p.tracks[1].gain, MAX_TRACK_GAIN);
        assert_eq!(p.tracks[1].pan, 0.0);
        let starts: Vec<u64> = p.regions.iter().map(|r| r.start_sample).collect();
        assert_eq!(starts, [100, 500, u64::MAX - 5]);
        assert_eq!(p.regions[0].gain, 0.0);
        assert_eq!(p.regions[1].gain, 0.0);
        assert_eq!(p.regions[2].gain, MAX_REGION_GAIN);
        assert_eq!(p.regions[2].len_samples, 5);
        assert_eq!(p.notes[0].sample, 3);
        assert_eq!(p.loop_range, None);
        assert!(p.has_content());

        let mut p = Plan::new(1, 48_000);
        p.loop_range = Some((10, 20));
        p.normalize();
        assert_eq!(p.loop_range, Some((10, 20)));
        assert!(!p.has_content());
    }

    #[test]
    fn normalize_drops_a_song_end_at_zero() {
        let mut p = Plan::new(1, 48_000);
        assert_eq!(p.song_end, None);
        p.song_end = Some(0);
        p.normalize();
        assert_eq!(p.song_end, None);
        p.song_end = Some(5000);
        p.normalize();
        assert_eq!(p.song_end, Some(5000));
    }

    fn note(sample: u64, on: bool, pitch: u8, track: usize) -> NoteEvent {
        NoteEvent {
            sample,
            on,
            pitch,
            velocity: 0.5,
            track,
        }
    }

    #[test]
    fn normalize_pairs_every_note_on_with_a_note_off() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); 2];
        p.regions = vec![region(0, 5000, 0, 1.0)];
        p.notes = vec![
            // Eine Note ohne Laenge auf einer klingenden Note: die klingende endet, die neue
            // dauert ein Sample.
            note(100, true, 60, 0),
            note(200, true, 60, 0),
            note(200, false, 60, 0),
            // Ueberlappend: das zweite Ein beendet das erste.
            note(300, true, 62, 0),
            note(400, true, 62, 0),
            note(500, false, 62, 0),
            // Aus ohne Ein faellt weg.
            note(600, false, 64, 1),
            // Gleiche Tonhoehe auf anderer Spur ist unabhaengig.
            note(300, true, 62, 1),
            note(450, false, 62, 1),
            // Unbekannte Spur und Tonhoehe ausserhalb von MIDI fallen weg.
            note(10, true, 60, 2),
            note(10, true, 128, 0),
            note(20, false, 128, 0),
            // Ein ohne Aus endet mit dem Inhalt des Plans (Ende des Bereichs bei 5000).
            note(700, true, 67, 1),
            // Ein ganz am Ende des Zahlenbereichs kann nicht enden und faellt weg.
            note(u64::MAX, true, 69, 0),
        ];
        p.normalize();
        let got: Vec<(u64, bool, u8, usize)> = p
            .notes
            .iter()
            .map(|n| (n.sample, n.on, n.pitch, n.track))
            .collect();
        assert_eq!(
            got,
            [
                (100, true, 60, 0),
                (200, false, 60, 0),
                (200, true, 60, 0),
                (201, false, 60, 0),
                (300, true, 62, 0),
                (300, true, 62, 1),
                (400, false, 62, 0),
                (400, true, 62, 0),
                (450, false, 62, 1),
                (500, false, 62, 0),
                (700, true, 67, 1),
                (5000, false, 67, 1),
            ]
        );

        // Ohne weiteren Inhalt endet eine offene Note ein Sample nach ihrem Beginn.
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default()];
        p.notes = vec![note(1000, true, 60, 0)];
        p.normalize();
        assert_eq!(p.notes.len(), 2);
        assert_eq!((p.notes[1].sample, p.notes[1].on), (1001, false));
    }

    #[test]
    fn a_note_without_length_lasts_one_sample() {
        // Ein und Aus am selben Sample, in dieser Reihenfolge: eine Note ohne Laenge. Sie dauert
        // ein Sample und haengt nicht bis zum Ende des Plans.
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default()];
        p.regions = vec![region(0, 5000, 0, 1.0)];
        p.notes = vec![note(100, true, 60, 0), note(100, false, 60, 0)];
        p.normalize();
        let got: Vec<(u64, bool)> = p.notes.iter().map(|n| (n.sample, n.on)).collect();
        assert_eq!(got, [(100, true), (101, false)]);

        // Aus vor Ein am selben Sample bleibt, wie es ist: das Aus beendet die vorige Note, das
        // Ein beginnt die naechste.
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default()];
        p.notes = vec![
            note(0, true, 60, 0),
            note(100, false, 60, 0),
            note(100, true, 60, 0),
            note(200, false, 60, 0),
        ];
        p.normalize();
        let got: Vec<(u64, bool)> = p.notes.iter().map(|n| (n.sample, n.on)).collect();
        assert_eq!(got, [(0, true), (100, false), (100, true), (200, false)]);

        // Eine Note ohne Laenge mitten in einer gleich hohen Note: die laufende endet dort, die
        // kurze dauert ein Sample, das spaetere Aus der langen ist ohne Ein und faellt weg.
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default()];
        p.notes = vec![
            note(0, true, 60, 0),
            note(50, true, 60, 0),
            note(50, false, 60, 0),
            note(300, false, 60, 0),
        ];
        p.normalize();
        let got: Vec<(u64, bool)> = p.notes.iter().map(|n| (n.sample, n.on)).collect();
        assert_eq!(got, [(0, true), (50, false), (50, true), (51, false)]);
    }

    fn lane(id: u32, target: PlanTarget, pts: &[(u64, f32)]) -> PlanLane {
        PlanLane {
            id,
            target,
            points: pts
                .iter()
                .map(|&(sample, value)| PlanPoint {
                    sample,
                    value,
                    curve: PointCurve::Linear,
                })
                .collect(),
            scale: None,
        }
    }

    #[test]
    fn normalize_sorts_lane_points_keeps_the_last_of_a_sample_and_clamps_values() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); 2];
        p.lanes = vec![
            lane(
                1,
                PlanTarget::TrackVolume(0),
                &[
                    (300, 1.0),
                    (100, -200.0),
                    (100, f32::NAN),
                    (200, 50.0),
                    (200, 3.0),
                ],
            ),
            lane(
                2,
                PlanTarget::TrackPan(1),
                &[(0, -3.0), (10, f32::INFINITY), (20, 2.0)],
            ),
        ];
        p.normalize();
        let pts = |l: &PlanLane| {
            l.points
                .iter()
                .map(|q| (q.sample, q.value))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            pts(&p.lanes[0]),
            vec![(100, LANE_SILENT_DB), (200, 3.0), (300, 1.0)]
        );
        assert_eq!(pts(&p.lanes[1]), vec![(0, -1.0), (20, 1.0)]);
    }

    #[test]
    fn normalize_drops_lanes_without_points_on_missing_or_unmixed_tracks_and_repeated_targets() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS + 3];
        p.lanes = vec![
            lane(1, PlanTarget::TrackVolume(0), &[]),
            lane(2, PlanTarget::TrackVolume(0), &[(0, f32::NAN)]),
            lane(3, PlanTarget::TrackVolume(0), &[(0, 0.0)]),
            lane(4, PlanTarget::TrackVolume(0), &[(0, -6.0)]),
            lane(5, PlanTarget::TrackPan(0), &[(0, 0.5)]),
            lane(6, PlanTarget::TrackPan(PLAN_MIX_TRACKS), &[(0, 0.5)]),
            lane(7, PlanTarget::TrackPan(PLAN_MIX_TRACKS + 3), &[(0, 0.5)]),
        ];
        p.normalize();
        let ids: Vec<u32> = p.lanes.iter().map(|l| l.id).collect();
        assert_eq!(ids, vec![3, 5]);
    }

    #[test]
    fn normalize_keeps_every_lane_of_the_mixed_tracks_within_the_cap() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS];
        for t in 0..PLAN_MIX_TRACKS {
            p.lanes
                .push(lane(t as u32, PlanTarget::TrackVolume(t), &[(0, 0.0)]));
            p.lanes
                .push(lane(1000 + t as u32, PlanTarget::TrackPan(t), &[(0, 0.0)]));
        }
        // Pegel und Pan allein sind hoechstens 2 * `PLAN_MIX_TRACKS` = 128 Ziele.
        p.normalize();
        assert_eq!(p.lanes.len(), 2 * PLAN_MIX_TRACKS);
        assert!(p.lanes.len() <= PLAN_MAX_LANES);
    }

    #[test]
    fn normalize_cuts_the_lanes_at_the_cap_and_keeps_the_first() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); PLAN_MIX_TRACKS];
        let mut id = 0;
        // 64 Spuren mit Pegel, Pan, Mute und zehn Sends: 832 verschiedene Ziele.
        for t in 0..PLAN_MIX_TRACKS {
            let mut targets = vec![
                PlanTarget::TrackVolume(t),
                PlanTarget::TrackPan(t),
                PlanTarget::TrackMute(t),
            ];
            targets.extend((0..MAX_SENDS as u8).map(|slot| PlanTarget::Send { track: t, slot }));
            for target in targets {
                p.lanes.push(lane(id, target, &[(0, 0.0)]));
                id += 1;
            }
        }
        assert!(p.lanes.len() > PLAN_MAX_LANES);
        p.normalize();
        assert_eq!(p.lanes.len(), PLAN_MAX_LANES);
        let ids: Vec<u32> = p.lanes.iter().map(|l| l.id).collect();
        assert_eq!(ids, (0..PLAN_MAX_LANES as u32).collect::<Vec<_>>());
    }

    fn scale() -> ParamScale {
        let d = ParamDescriptor::new(rustdaw_model::ParamId(0), "p", 0.0, 10.0, 5.0).unwrap();
        ParamScale::new(Arc::new(d), 0.0)
    }

    #[test]
    fn normalize_checks_send_slots_insert_targets_and_scales() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default(); 2];
        let eq = InsertKind::Eq;
        let insert = |track, slot, param, kind| PlanTarget::Insert {
            track,
            slot,
            param,
            kind,
        };
        let with_scale = |id, target| {
            let mut l = lane(id, target, &[(0, 0.5)]);
            l.scale = Some(scale());
            l
        };
        p.lanes = vec![
            lane(1, PlanTarget::Send { track: 0, slot: 9 }, &[(0, 0.0)]),
            lane(2, PlanTarget::Send { track: 0, slot: 10 }, &[(0, 0.0)]),
            lane(3, PlanTarget::Send { track: 2, slot: 0 }, &[(0, 0.0)]),
            with_scale(4, insert(0, 0, 19, eq)),
            with_scale(5, insert(0, 0, 20, eq)),
            with_scale(6, insert(0, 10, 0, eq)),
            with_scale(7, insert(5, 0, 0, eq)),
            lane(8, insert(1, 0, 0, eq), &[(0, 0.5)]),
            with_scale(
                9,
                PlanTarget::MasterInsert {
                    slot: 9,
                    param: 1,
                    kind: InsertKind::Limiter,
                },
            ),
            with_scale(
                10,
                PlanTarget::MasterInsert {
                    slot: 9,
                    param: 2,
                    kind: InsertKind::Limiter,
                },
            ),
            lane(11, PlanTarget::MasterVolume, &[(0, 100.0)]),
            // Eine Skala an einer Pegel Lane ist falsch.
            with_scale(12, PlanTarget::TrackVolume(0)),
        ];
        p.normalize();
        let ids: Vec<u32> = p.lanes.iter().map(|l| l.id).collect();
        assert_eq!(ids, vec![1, 4, 9, 11]);
        let master = p.lanes.last().unwrap();
        assert_eq!(master.points[0].value, LANE_MASTER_MAX_DB);
    }

    #[test]
    fn normalize_limits_mute_and_insert_values_to_the_unit_range() {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default()];
        let mut ins = lane(
            2,
            PlanTarget::Insert {
                track: 0,
                slot: 0,
                param: 0,
                kind: InsertKind::Delay,
            },
            &[(0, -3.0), (10, 7.0)],
        );
        ins.scale = Some(scale());
        p.lanes = vec![
            lane(1, PlanTarget::TrackMute(0), &[(0, -1.0), (10, 9.0)]),
            ins,
        ];
        p.normalize();
        for l in &p.lanes {
            let v: Vec<f32> = l.points.iter().map(|q| q.value).collect();
            assert_eq!(v, vec![0.0, 1.0], "lane {}", l.id);
        }
    }

    #[test]
    fn param_scale_maps_through_the_descriptor_and_takes_the_offset_off() {
        let s = scale();
        assert_eq!((s.value(0.0), s.value(0.5), s.value(1.0)), (0.0, 5.0, 10.0));
        assert_eq!(s.value(f32::NAN), 5.0, "NaN gibt den Standardwert");
        let shifted = ParamScale::new(s.descriptor.clone(), 1.0);
        assert_eq!(shifted.value(0.0), -1.0);
    }

    struct Silent;

    impl FrameSource for Silent {
        fn position(&mut self) -> u64 {
            0
        }
        fn ready(&mut self) -> bool {
            true
        }
        fn seek(&mut self, _: u64) {}
        fn read(&mut self, _: &mut [f32]) -> usize {
            0
        }
    }

    /// Gestreamter Bereich ab `start` mit seiner Zelle unter dem Schluessel `(file, offset)`.
    fn streamed_region(start: u64, file: u64, offset: u64) -> (AudioRegion, StreamCell) {
        let mut r = region(start, 100, 0, 1.0);
        r.audio = Arc::new(ClipAudio::streamed(100));
        let key = crate::stream::StreamKey { file, offset };
        let cell = StreamCell::new(&r.audio, key, Box::new(Silent), Box::new(())).unwrap();
        (r, cell)
    }

    fn plan_with(parts: Vec<(AudioRegion, StreamCell)>) -> Plan {
        let mut p = Plan::new(1, 48_000);
        p.tracks = vec![PlanTrack::default()];
        for (r, c) in parts {
            p.regions.push(r);
            p.streams.push(c);
        }
        p
    }

    /// Jeder gestreamte Bereich zeigt auf die Zelle mit seiner Kennung.
    fn assert_slots_match(p: &mut Plan) {
        for r in &p.regions {
            let id = r.audio.stream_id().expect("gestreamt");
            let slot = r.stream_slot.expect("Zelle") as usize;
            assert_eq!(p.streams[slot].id(), id);
            assert!(stream_cell(&mut p.streams, r).is_some());
        }
    }

    #[test]
    fn normalize_points_each_region_at_its_sorted_cell() {
        // Eingabe unsortiert: Schluessel fallen, Bereiche steigen. Nach dem Sortieren der Zellen
        // liegt die Zelle des ersten Bereichs hinten.
        let parts = (0..6u64)
            .map(|i| streamed_region(i * 10, 1, 500 - i * 50))
            .collect();
        let mut p = plan_with(parts);
        p.normalize();
        let keys: Vec<_> = p.streams.iter().map(StreamCell::key).collect();
        assert!(keys.windows(2).all(|w| w[0] <= w[1]));
        assert_eq!(p.regions[0].stream_slot, Some(5));
        assert_eq!(p.regions[5].stream_slot, Some(0));
        assert_slots_match(&mut p);
    }

    #[test]
    fn normalize_keeps_the_mapping_with_duplicate_keys_and_resorted_regions() {
        // Je zwei Zellen mit demselben Schluessel, Bereiche in falscher Reihenfolge: auch das
        // Sortieren der Bereiche (nach Beginn) darf die Zuordnung nicht verschieben.
        let parts = [(30, 7), (10, 7), (20, 3), (0, 3), (40, 7)]
            .map(|(start, offset)| streamed_region(start, 2, offset))
            .into();
        let mut p = plan_with(parts);
        p.normalize();
        assert_eq!(p.regions.len(), 5);
        assert!(
            p.regions
                .windows(2)
                .all(|w| w[0].start_sample <= w[1].start_sample)
        );
        assert_slots_match(&mut p);
        // Verschiedene Bereiche, verschiedene Zellen, auch bei gleichem Schluessel.
        let mut slots: Vec<_> = p.regions.iter().map(|r| r.stream_slot).collect();
        slots.sort();
        slots.dedup();
        assert_eq!(slots.len(), 5);
    }

    #[test]
    fn normalize_gives_regions_without_a_cell_or_stream_no_slot() {
        let (mut orphan, _unused) = streamed_region(0, 1, 0);
        orphan.stream_slot = Some(0);
        let mut mem = region(10, 100, 0, 1.0);
        mem.stream_slot = Some(0);
        let mut p = plan_with(vec![]);
        p.regions = vec![orphan, mem];
        p.normalize();
        assert_eq!(p.regions[0].stream_slot, None, "gestreamt ohne Zelle");
        assert_eq!(p.regions[1].stream_slot, None, "aus dem Speicher");
        assert!(stream_cell(&mut p.streams, &p.regions[0]).is_none());
    }

    #[test]
    fn a_bad_slot_means_no_cell_never_a_panic_or_a_foreign_cell() {
        let mut p = plan_with(vec![streamed_region(0, 1, 0), streamed_region(10, 1, 100)]);
        p.normalize();
        let mut r = p.regions[0].clone();
        let own = r.stream_slot;
        r.stream_slot = Some(u32::MAX);
        assert!(
            stream_cell(&mut p.streams, &r).is_none(),
            "ausser Reichweite"
        );
        r.stream_slot = None;
        assert!(stream_cell(&mut p.streams, &r).is_none(), "ohne Index");
        // Der Index der anderen Zelle: andere Kennung, also keine Zelle.
        r.stream_slot = own.map(|s| 1 - s);
        assert!(stream_cell(&mut p.streams, &r).is_none(), "fremde Zelle");
        r.stream_slot = own;
        assert!(stream_cell(&mut p.streams, &r).is_some());
    }
}
