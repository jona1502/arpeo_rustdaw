//! Insert Ketten fuer Spuren und Master.
//!
//! Jede Spur und der Master haben eine Kette mit `INSERT_SLOTS` Plaetzen. Ein Platz haelt
//! hoechstens eine Instanz (`Box<InsertFx>`), nur die gewaehlte Art kostet Speicher. Die
//! Instanz wird nie im Audio Thread gebaut oder freigegeben: die Sendeseite
//! (`CommandSender`) baut sie und reicht sie ueber einen zweiten Ring an die Engine, die
//! Engine tauscht nur Zeiger (`install`) und schickt die alte Instanz ueber einen
//! Rueckgabe Ring zurueck, wo die Sendeseite sie freigibt. Die Abwaegung steht im ADR 0004
//! (Nachtrag Effekte 2). Beim Wechsel der Art gehen die Parameter der alten Art verloren,
//! die Oberflaeche kennt ihren Zustand und sendet ihn neu.
//!
//! Die Reihenfolge der Plaetze ist die Reihenfolge der Bearbeitung, leere Plaetze und
//! uebersprungene (Bypass) Plaetze kosten nichts und lassen das Signal bitgleich.
//!
//! Bypass blendet linear ueber `PARAM_RAMP_MS` (10 ms) zwischen Effekt und Trockensignal ueber,
//! statt hart zu schneiden. Waehrend der Ueberblendung laeuft der Effekt weiter, das
//! Trockensignal liegt in einem festen Puffer der Kette (`FADE_BLOCK` Frames, laengere Bloecke
//! laufen in Stuecken). Erst wenn die Ueberblendung zum Bypass fertig ist, steht der Effekt still
//! und das Signal ist bitgleich trocken. Wer vor dem Ende zurueckschaltet, blendet vom aktuellen
//! Stand zurueck, der Effekt behaelt dabei seinen Zustand. Vor dem ersten verarbeiteten Frame
//! schaltet der Bypass sofort. Wahlwerte der Effekte (Kennlinie, Detektor, Stufen, Schalter)
//! gelten sofort, stetige Werte glaetten die Effekte in `rustdaw_dsp` selbst.
//!
//! Parametertabelle (`param` in `set_param`, Werte wie in `rustdaw_dsp`, dort geklemmt):
//!
//! | Art     | param   | Bedeutung                                              |
//! |---------|---------|--------------------------------------------------------|
//! | Eq      | 0..=14  | Band `param / 3`, Feld `param % 3`: 0 Frequenz in Hz,  |
//! |         |         | 1 Guete Q, 2 Gain in dB (Baender 0 bis 4)              |
//! | Eq      | 15..=19 | Band `param - 15` ein (Wert ab 0.5) oder aus           |
//! | Delay   | 0       | Zeit in ms (0 bis 2000)                                |
//! | Delay   | 1       | Rueckkopplung (0 bis 0.95)                             |
//! | Delay   | 2       | Mischung (0 trocken bis 1 nur Effekt)                  |
//! | Delay   | 3       | Ping Pong ein (Wert ab 0.5) oder aus                   |
//! | Delay   | 4       | Daempfung in Hz (100 bis 20000)                        |
//! | Reverb  | 0       | Raumgroesse (0 bis 1)                                  |
//! | Reverb  | 1       | Daempfung (0 bis 1)                                    |
//! | Reverb  | 2       | Breite (0 bis 1)                                       |
//! | Reverb  | 3       | Mischung (0 trocken bis 1 nur Hall)                    |
//! | Reverb  | 4       | Vorverzoegerung in ms (0 bis 200)                      |
//! | Limiter | 0       | Obergrenze in dBFS (-60 bis 0)                         |
//! | Limiter | 1       | Rueckstellzeit in ms (1 bis 2000)                      |
//! | Compressor | 0    | Schwelle in dB (-80 bis 0, Start -18)                  |
//! | Compressor | 1    | Verhaeltnis (1 bis 100, Start 2)                       |
//! | Compressor | 2    | Kniebreite in dB (0 bis 48, Start 6)                   |
//! | Compressor | 3    | Anstiegszeit in ms (0.01 bis 500, Start 10)            |
//! | Compressor | 4    | Rueckstellzeit in ms (1 bis 5000, Start 100)           |
//! | Compressor | 5    | Ausgleich in dB (-24 bis 36, Start 0)                  |
//! | Compressor | 6    | Mischung (0 trocken bis 1 voll, Start 1)               |
//! | Compressor | 7    | Auto Rueckstellung ein (Wert ab 0.5) oder aus (Start)  |
//! | Compressor | 8    | Auto Ausgleich ein (Wert ab 0.5) oder aus (Start)      |
//! | Compressor | 9    | Detektor: Effektivwert (ab 0.5) oder Spitze (Start)    |
//! | Compressor | 10   | Hochpass im Detektor in Hz (20 bis 2000, 0 aus, Start) |
//! | Compressor | 11   | Kanalkopplung (0 bis 1, Start 1)                       |
//! | Chorus  | 0       | Rate in Hz (0.05 bis 10, Start 0.8)                    |
//! | Chorus  | 1       | Tiefe (0 bis 1, Start 0.5)                             |
//! | Chorus  | 2       | Verzoegerung in ms (5 bis 30, Start 12)                |
//! | Chorus  | 3       | Rueckkopplung (-0.8 bis 0.8, Start 0)                  |
//! | Chorus  | 4       | Mischung (0 bis 1, Start 0.5)                          |
//! | Chorus  | 5       | Breite (0 mono bis 1, Start 1)                         |
//! | Chorus  | 6       | Stimmen je Seite (2 oder 3, gerundet, Start 3)         |
//! | Flanger | 0       | Rate in Hz (0.01 bis 20, Start 0.3)                    |
//! | Flanger | 1       | Tiefe (0 bis 1, Start 0.7)                             |
//! | Flanger | 2       | Verzoegerung in ms (0.2 bis 8, Start 2)                |
//! | Flanger | 3       | Rueckkopplung (-0.95 bis 0.95, Start 0.5)              |
//! | Flanger | 4       | Mischung (0 bis 1, Start 0.5)                          |
//! | Flanger | 5       | Stereo Versatz (0 bis 1, Start 0.5)                    |
//! | Phaser  | 0       | Rate in Hz (0.01 bis 20, Start 0.4)                    |
//! | Phaser  | 1       | Tiefe (0 bis 1, Start 0.7)                             |
//! | Phaser  | 2       | Mittenfrequenz in Hz (100 bis 8000, Start 1000)        |
//! | Phaser  | 3       | Rueckkopplung (-0.95 bis 0.95, Start 0.3)              |
//! | Phaser  | 4       | Mischung (0 bis 1, Start 0.5)                          |
//! | Phaser  | 5       | Stereo Versatz (0 bis 1, Start 0.5)                    |
//! | Phaser  | 6       | Stufen (4, 6, 8 oder 12, sonst abgerundet, Start 4)    |
//! | Saturation | 0    | Kennlinie, gerundet: 0 weich, 1 hart, 2 Roehre, 3 Faltung |
//! | Saturation | 1    | Drive in dB (0 bis 40, Start 6)                        |
//! | Saturation | 2    | Ausgangspegel in dB (-24 bis 12, Start 0)              |
//! | Saturation | 3    | Mischung (0 bis 1, Start 1)                            |
//! | Saturation | 4    | Klang (Tiefpass) in Hz (200 bis 20000, Start 20000)    |
//! | Saturation | 5    | 2x Oversampling ein (ab 0.5, Start) oder aus           |
//! | Bitcrusher | 0    | Bittiefe (1 bis 24, Start 8)                           |
//! | Bitcrusher | 1    | Ziel Abtastrate in Hz (100 bis 192000, Start 12000)    |
//! | Bitcrusher | 2    | Mischung (0 bis 1, Start 1)                            |
//! | Gate    | 0       | Schwelle in dB (-80 bis 0, Start -40)                  |
//! | Gate    | 1       | Tiefe in dB (0 bis 80, Start 80)                       |
//! | Gate    | 2       | Verhaeltnis (1 bis 100, Start 100 = hartes Gate)       |
//! | Gate    | 3       | Anstiegszeit in ms (0.01 bis 500, Start 1)             |
//! | Gate    | 4       | Haltezeit in ms (0 bis 2000, Start 50)                 |
//! | Gate    | 5       | Rueckstellzeit in ms (1 bis 5000, Start 100)           |
//! | Gate    | 6       | Hysterese in dB (0 bis 24, Start 3)                    |
//! | Gate    | 7       | Hochpass im Detektor in Hz (20 bis 2000, 0 aus, Start) |
//! | Gate    | 8       | Tiefpass im Detektor in Hz (200 bis 20000, 0 aus, Start) |
//! | DeEsser | 0       | Frequenz in Hz (1000 bis 16000, Start 6500)            |
//! | DeEsser | 1       | Guete Q des Bandpasses (0.3 bis 10, Start 2)           |
//! | DeEsser | 2       | Detektor: Hochpass (ab 0.5) oder Bandpass (Start)      |
//! | DeEsser | 3       | Schwelle in dB (-60 bis 0, Start -30)                  |
//! | DeEsser | 4       | Verhaeltnis (1 bis 100, Start 4)                       |
//! | DeEsser | 5       | Anstiegszeit in ms (0.01 bis 50, Start 0.5)            |
//! | DeEsser | 6       | Rueckstellzeit in ms (1 bis 1000, Start 50)            |
//! | DeEsser | 7       | Split Modus (ab 0.5, nur Hoehen) oder Wideband (Start) |
//! | DeEsser | 8       | Hoermodus ein (ab 0.5) oder aus (Start)                |
//! | Denoise | 0       | Staerke 0 bis 1 (Start 0.5, bis -30 dB Absenkung)      |
//! | Denoise | 1       | Hoehen schonen 0 bis 1 (Start 0)                       |
//!
//! `Rack` (Studio Effekte): die Tabelle steht je Art in `rustdaw_dsp::rack`.
//!
//! `External` (Plugins, siehe `external`) hat hier keine Parameter, sie gehen an ihren Prozess.
//!
//! Sidechain in Plan Ketten: siehe `plan::PlanKey`. In den anderen Ketten: ein Kompressor, Gate oder
//! Plugin Platz kann eine Schluesselquelle haben (`set_sidechain`, Befehl
//! `SetInsertSidechain`). Der Schluessel ist das Signal der Quellspur nach dem Sampler und vor
//! allen Inserts, vor Gain, Pan und Mute (Pre Fader), aus dem aktuellen Block. Weil er vor jedem
//! Insert abgegriffen wird, haengt er nie von einer Insert Kette ab: es gibt keine Kreise, auch
//! nicht, wenn eine Spur sich selbst oder zwei Spuren sich gegenseitig als Quelle nehmen. Gain
//! und Pan der Quellspur aendern den Schluessel nicht, auch bei Gain 0 schluesselt sie weiter.
//! Mute dagegen hindert die Spur, ihre Steps anzuschlagen, dann gibt es keinen neuen Schluessel. Die Engine rendert dafuer erst alle Sampler
//! in feste Schluesselpuffer und fuehrt danach die Ketten aus. Auch der Master Kompressor oder
//! das Master Gate kann eine Spur als Quelle nehmen. Beim Gate steuert der Schluessel nur den
//! Detektor (mit dessen Filtern), das bearbeitete Signal bleibt das eigene. Der De Esser hat
//! keinen externen Schluessel. Eine neue Art im Platz loest die Quelle.
//!
//! Ein `param` jenseits der Tabelle, ein Platz ausserhalb der Kette, ein leerer Platz und
//! ein nicht endlicher Wert werden ignoriert. Parameter gelten fuer die Instanz im Platz.
//!
//! **Latenz (ADR 0055).** Der Limiter (Vorausschau 0,5 ms) und die Rauschunterdrueckung (128 Frames
//! bei 48 kHz) verzoegern. Jede Instanz meldet das ([`InsertFx::latency_samples`]),
//! die Kette die Summe ([`InsertChain::latency`]), der Mixer gleicht die anderen Wege danach aus.
//! Ein latenter Platz behaelt seine Verzoegerung auch im Bypass: das Trockensignal laeuft dann
//! durch eine eigene Leitung gleicher Laenge ([`DryDelay`]), die Spur springt nicht in der Zeit.
//! Kommt er aus dem Bypass, rechnet der Effekt erst so lange mit, wie er verzoegert, und blendet
//! dann ueber. Wird er in eine laufende Kette gesetzt, bleibt das Signal ebenso lange
//! unveraendert und geht dann mit der Ueberblendung auf den verzoegerten Weg. Wird ein latenter
//! Effekt entfernt oder ersetzt, springt die Spur um seine Latenz nach vorn, der Pegelsprung dabei
//! wird ueber dieselbe Zeit ausgeglichen (`Declick`).
//!
//! **Latenz im Betrieb (ADR 0074).** Ein Regler eines Studio Effekts darf die Latenz aendern
//! (`rustdaw_dsp::rack`). Umgeschaltet wird nur, was gerade nicht zu hoeren ist (`Switch`): der
//! Platz blendet auf das Trockensignal an der alten Stelle, dann bekommt der Effekt seinen Wert
//! (`commit_switch`, der Ausgleich rechnet neu), und sobald der neue Weg gefuellt ist, blendet der
//! Platz dorthin. Kommt dabei ein weiterer Wert, gilt der letzte nach dieser Blende.
//!
//! **Einsetzen, Ersetzen und Entfernen im Betrieb** knacken nicht. Ein neuer Effekt ohne Latenz
//! bekommt seinen Eingang ueber dieselben 10 ms eingeblendet, waehrend das Trockensignal
//! ausblendet: so beginnen auch ein Echo und ein Hall weich. Ein ersetzter Effekt arbeitet weiter,
//! bis der neue nach seiner Latenz etwas liefert, und blendet dann direkt auf ihn (`Leaving`),
//! unbearbeitet kommt dazwischen nichts durch. Erst dann holt ihn die Engine mit
//! [`InsertChain::take_left`] ab. Fremde Instanzen gehen sofort zurueck, ihr Rack braucht sie,
//! dort gleicht `Declick` den Pegelsprung aus. Laeuft beim Ersetzen noch eine andere Blende, etwa
//! beim Umschalten der Latenz, nimmt der alte Effekt sie mit (`Mix`).

use crate::analysis::Probe;
use crate::delay_line::ease;
use crate::external::{
    ExternalControl, ExternalFx, ExternalInsert, ExternalNote, ExternalTransport,
};
use crate::guide::GuideView;
use crate::meter_fx::MeterFx;
use crate::notes::NOTE_BLOCK;
use crate::reduction::ReductionWriter;
use std::ops::Range;

use rustdaw_dsp::bitcrusher::Bitcrusher;
use rustdaw_dsp::chorus::Chorus;
use rustdaw_dsp::compressor::{Compressor, DetectorMode};
use rustdaw_dsp::deesser::{DeEsser, DeEsserMode, DetectorFilter};
use rustdaw_dsp::delay::Delay;
use rustdaw_dsp::denoise::Denoise;
use rustdaw_dsp::effect::Effect;
use rustdaw_dsp::eq::{NUM_BANDS, ParametricEq};
use rustdaw_dsp::flanger::Flanger;
use rustdaw_dsp::gate::Gate;
use rustdaw_dsp::limiter::Limiter;
use rustdaw_dsp::phaser::Phaser;
use rustdaw_dsp::rack::{PitchReading, RackEffect, RackKind};
use rustdaw_dsp::reverb::Reverb;
use rustdaw_dsp::saturation::{Saturation, SaturationMode};
use rustdaw_dsp::smooth::{Ramp, ramp_len};

/// Plaetze je Kette.
/// So viele wie das Modell (A bis J), damit jeder Platz der Oberflaeche eine Kette trifft.
pub const INSERT_SLOTS: usize = 10;
/// Laengster Delay Puffer in Millisekunden.
const DELAY_MAX_MS: f32 = 2000.0;
/// Laengste Vorverzoegerung des Halls in Millisekunden.
const REVERB_PREDELAY_MAX_MS: f32 = 200.0;
/// Laengste Verzoegerung von Chorus und Flanger in Millisekunden.
const MOD_DELAY_MAX_MS: f32 = 30.0;
/// So lange laeuft eine fremde Instanz ohne hoerbaren Ausgang weiter. Ihre Pausen kennt niemand,
/// vier Sekunden decken lange Echos.
const EXTERNAL_GAP_MS: f32 = 4000.0;
/// Vorausschau des Insert Limiters in Millisekunden.
const LIMITER_LOOKAHEAD_MS: f32 = 0.5;
/// Groesstes Stueck einer Bypass Ueberblendung in Frames, so lang ist der Puffer fuer das
/// Trockensignal.
const FADE_BLOCK: usize = 256;

/// Verzoegerung des Trockenwegs eines latenten Effekts, so lang wie seine groesste Latenz. Entsteht
/// mit der Instanz ausserhalb des Audio Threads.
pub struct DryDelay {
    left: Box<[f32]>,
    right: Box<[f32]>,
    /// Naechste Schreibstelle, dort liegt der aelteste Frame.
    at: usize,
}

impl DryDelay {
    pub(crate) fn new(frames: usize) -> Self {
        Self {
            left: vec![0.0; frames].into_boxed_slice(),
            right: vec![0.0; frames].into_boxed_slice(),
            at: 0,
        }
    }

    /// Schreibt `near` in die Leitung und um `delay` Frames verzoegert nach `far`. `near` selbst
    /// kommt um `early` Frames verzoegert zurueck, 0 laesst es unveraendert.
    fn process(&mut self, near: [&mut [f32]; 2], early: usize, far: [&mut [f32]; 2], delay: usize) {
        let len = self.left.len();
        let ([nl, nr], [fl, fr]) = (near, far);
        for (((nl, nr), fl), fr) in nl.iter_mut().zip(nr).zip(fl).zip(fr) {
            let now = (*nl, *nr);
            let (left, right) = (&self.left, &self.right);
            let at = self.at;
            let read = |age: usize| {
                let age = age.min(len);
                let i = if at >= age { at - age } else { at + len - age };
                match (left.get(i), right.get(i)) {
                    (Some(&l), Some(&r)) if age > 0 => (l, r),
                    _ => now,
                }
            };
            (*fl, *fr) = read(delay);
            (*nl, *nr) = read(early);
            if let (Some(l), Some(r)) = (self.left.get_mut(at), self.right.get_mut(at)) {
                (*l, *r) = now;
            }
            self.at = if at + 1 >= len { 0 } else { at + 1 };
        }
    }

    fn clear(&mut self) {
        self.left.fill(0.0);
        self.right.fill(0.0);
    }
}

/// Gleicht den Pegelsprung aus, der beim Entfernen oder Ersetzen eines Effekts entsteht: der erste
/// Frame danach beginnt beim letzten Ausgang davor, der Unterschied faellt linear auf 0.
#[derive(Clone, Copy, Default)]
struct Declick {
    /// Die letzten drei Frames des Ausgangs, der neueste zuerst.
    last: [(f32, f32); 3],
    pending: bool,
    offset: (f32, f32),
    left: u32,
    len: u32,
}

/// Wo ein glattes Signal nach `c`, `b`, `a` weiterginge. Bei Hoehen sagt die Steigung nichts, dann
/// bleibt der letzte Wert.
fn expect(a: f32, b: f32, c: f32) -> f32 {
    let slope = a - b;
    if (slope - (b - c)).abs() < 0.5 * slope.abs() {
        a + slope
    } else {
        a
    }
}

impl Declick {
    fn active(&self) -> bool {
        self.pending || self.left > 0
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if self.pending
            && let (Some(&l), Some(&r)) = (left.first(), right.first())
        {
            self.pending = false;
            let [a, b, c] = self.last;
            self.offset = (expect(a.0, b.0, c.0) - l, expect(a.1, b.1, c.1) - r);
            self.left = self.len;
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.left == 0 {
                break;
            }
            let g = self.left as f32 / self.len as f32;
            *l += self.offset.0 * g;
            *r += self.offset.1 * g;
            self.left -= 1;
        }
        let tail = left.len().saturating_sub(self.last.len());
        for (&l, &r) in left.iter().zip(right.iter()).skip(tail) {
            self.last = [(l, r), self.last[0], self.last[1]];
        }
    }

    fn reset(&mut self) {
        *self = Self {
            len: self.len,
            ..Self::default()
        };
    }
}

/// Art eines Effekts in einem Insert Platz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertKind {
    Eq,
    Delay,
    Reverb,
    Limiter,
    Compressor,
    Chorus,
    Flanger,
    Phaser,
    Saturation,
    Bitcrusher,
    Gate,
    DeEsser,
    Denoise,
    /// Ein Studio Effekt, seine Regler stehen in [`RackKind::params`].
    Rack(RackKind),
    /// Eine fremde Instanz mit dieser Kennung, siehe `external`.
    External(u64),
}

impl InsertKind {
    /// Anzahl gueltiger `param` Werte dieser Art (0 bis `param_count() - 1`).
    pub fn param_count(self) -> u8 {
        match self {
            Self::Eq => (NUM_BANDS * 4) as u8,
            Self::Delay | Self::Reverb => 5,
            Self::Limiter => 2,
            Self::Compressor => 12,
            Self::Chorus | Self::Phaser => 7,
            Self::Flanger | Self::Saturation => 6,
            Self::Bitcrusher => 3,
            Self::Gate | Self::DeEsser => 9,
            Self::Denoise => 2,
            Self::Rack(kind) => u8::try_from(kind.params().len()).unwrap_or(u8::MAX),
            Self::External(_) => 0,
        }
    }
}

/// Wohin ein Insert Befehl zielt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsertTarget {
    /// Spur des Testmusters (Index wie `Engine::new`).
    Track(usize),
    /// Insert Kette der Plan Spuren (`0..PLAN_MIX_TRACKS`), die Nummer aus `PlanTrack::inserts`,
    /// nicht der Index der Spur im Plan.
    Plan(usize),
    Master,
}

/// Eine fertig gebaute Effekt Instanz fuer einen Insert Platz.
///
/// Bauen und Freigeben allokieren und gehoeren nicht in den Audio Thread, siehe Moduldoku.
// Die Varianten sind verschieden gross (der EQ haelt seine Baender inline), die Instanz liegt ohnehin
// einzeln auf dem Heap und der Unterschied ist klein gegen die Puffer von Delay und Hall.
#[allow(clippy::large_enum_variant)]
pub enum InsertFx {
    Eq(ParametricEq),
    Delay(Delay),
    Reverb(Reverb),
    Limiter(Limiter, DryDelay),
    Compressor(Compressor),
    Chorus(Chorus),
    Flanger(Flanger),
    Phaser(Phaser),
    Saturation(Saturation),
    Bitcrusher(Bitcrusher),
    Gate(Gate),
    DeEsser(DeEsser),
    Denoise(Denoise, DryDelay),
    Rack(RackKind, Box<dyn RackEffect>, DryDelay),
    /// `RackKind::Loudness`: laesst durch und gibt eine Kopie an den Messthread.
    Loudness(MeterFx),
    External(ExternalInsert),
}

impl InsertFx {
    /// Verpackt eine fremde Instanz, hier wird allokiert (nicht im Audio Thread).
    pub fn external(fx: Box<dyn ExternalFx>) -> Self {
        Self::External(ExternalInsert::new(fx))
    }

    /// Verpackt einen Studio Effekt samt Trockenweg fuer seine groesste Latenz, hier wird
    /// allokiert (nicht im Audio Thread).
    pub fn rack(kind: RackKind, fx: Box<dyn RackEffect>) -> Self {
        let dry = DryDelay::new(fx.max_latency_samples());
        Self::Rack(kind, fx, dry)
    }

    /// Baut eine Instanz der Art, hier wird allokiert (nicht im Audio Thread). Eine fremde
    /// Instanz laesst sich so nicht bauen, `InsertKind::External` ergibt einen Durchgang.
    pub fn new(kind: InsertKind, sample_rate: f32) -> Self {
        match kind {
            InsertKind::Eq => Self::Eq(ParametricEq::new(sample_rate)),
            InsertKind::Delay => Self::Delay(Delay::new(sample_rate, sample_rate, DELAY_MAX_MS)),
            InsertKind::Reverb => Self::Reverb(Reverb::new(sample_rate, sample_rate)),
            InsertKind::Limiter => {
                let fx = Limiter::new(sample_rate, sample_rate, LIMITER_LOOKAHEAD_MS);
                let dry = DryDelay::new(fx.latency_samples());
                Self::Limiter(fx, dry)
            }
            InsertKind::Compressor => Self::Compressor(Compressor::new(sample_rate)),
            InsertKind::Chorus => Self::Chorus(Chorus::new(sample_rate, sample_rate)),
            InsertKind::Flanger => Self::Flanger(Flanger::new(sample_rate, sample_rate)),
            InsertKind::Phaser => Self::Phaser(Phaser::new(sample_rate, sample_rate)),
            InsertKind::Saturation => Self::Saturation(Saturation::new(sample_rate, sample_rate)),
            InsertKind::Bitcrusher => Self::Bitcrusher(Bitcrusher::new(sample_rate)),
            InsertKind::Gate => Self::Gate(Gate::new(sample_rate)),
            InsertKind::DeEsser => Self::DeEsser(DeEsser::new(sample_rate)),
            InsertKind::Denoise => {
                let fx = Denoise::new(sample_rate);
                let dry = DryDelay::new(fx.latency_samples());
                Self::Denoise(fx, dry)
            }
            InsertKind::Rack(RackKind::Loudness) => Self::Loudness(MeterFx::default()),
            InsertKind::Rack(kind) => Self::rack(kind, kind.build(sample_rate)),
            InsertKind::External(token) => Self::External(ExternalInsert::absent(token)),
        }
    }

    /// Art der Instanz.
    pub fn kind(&self) -> InsertKind {
        match self {
            Self::Eq(_) => InsertKind::Eq,
            Self::Delay(_) => InsertKind::Delay,
            Self::Reverb(_) => InsertKind::Reverb,
            Self::Limiter(..) => InsertKind::Limiter,
            Self::Compressor(_) => InsertKind::Compressor,
            Self::Chorus(_) => InsertKind::Chorus,
            Self::Flanger(_) => InsertKind::Flanger,
            Self::Phaser(_) => InsertKind::Phaser,
            Self::Saturation(_) => InsertKind::Saturation,
            Self::Bitcrusher(_) => InsertKind::Bitcrusher,
            Self::Gate(_) => InsertKind::Gate,
            Self::DeEsser(_) => InsertKind::DeEsser,
            Self::Denoise(..) => InsertKind::Denoise,
            Self::Rack(kind, ..) => InsertKind::Rack(*kind),
            Self::Loudness(_) => InsertKind::Rack(RackKind::Loudness),
            Self::External(fx) => InsertKind::External(fx.token()),
        }
    }

    /// Verzoegerung des Effekts in Frames, 0 fuer die meisten: es verzoegern Limiter,
    /// Rauschunterdrueckung und manche fremde Instanz.
    pub fn latency_samples(&self) -> usize {
        match self {
            Self::Limiter(fx, _) => fx.latency_samples(),
            Self::Denoise(fx, _) => fx.latency_samples(),
            Self::Rack(_, fx, _) => fx.latency_samples(),
            Self::External(fx) => fx.latency_samples(),
            _ => 0,
        }
    }

    /// Aktuelle Absenkung in dB als positive Zahl, `None` bei Arten, die nichts absenken.
    pub fn reduction_db(&self) -> Option<f32> {
        match self {
            Self::Limiter(fx, _) => Some(fx.gain_reduction_db()),
            Self::Compressor(fx) => Some(fx.gain_reduction_db()),
            Self::Gate(fx) => Some(fx.gain_reduction_db()),
            Self::DeEsser(fx) => Some(fx.gain_reduction_db()),
            Self::Denoise(fx, _) => Some(fx.gain_reduction_db()),
            Self::Rack(_, fx, _) => fx.reduction_db(),
            _ => None,
        }
    }

    /// Was eine Tonhoehen Korrektur gerade hoert, `None` bei allen anderen Arten.
    pub fn pitch_reading(&self) -> Option<PitchReading> {
        match self {
            Self::Rack(_, fx, _) => fx.pitch_reading(),
            _ => None,
        }
    }

    fn dry_mut(&mut self) -> Option<&mut DryDelay> {
        match self {
            Self::Limiter(_, dry) | Self::Denoise(_, dry) | Self::Rack(_, _, dry) => Some(dry),
            Self::External(fx) => Some(&mut fx.dry),
            _ => None,
        }
    }

    /// Der Regler, der die Latenz aendert, in seiner Vorgabe.
    fn latency_switch(&self) -> Option<Switch> {
        let Self::Rack(_, fx, _) = self else {
            return None;
        };
        let (param, p) = (0..).zip(fx.params()).find(|(_, p)| p.latency)?;
        Some(Switch {
            param,
            now: p.default,
            want: p.default,
        })
    }

    /// Ob die Art grosse Puffer haelt (Delay, Hall, Chorus, Flanger), deren Loeschen teuer ist
    /// (ein Delay von 2 s: rund 768 KB bei 48 kHz).
    fn has_buffers(&self) -> bool {
        match self {
            Self::Delay(_) | Self::Reverb(_) | Self::Chorus(_) | Self::Flanger(_) => true,
            Self::Rack(_, fx, _) => fx.silent_gap_ms() > 0.0,
            _ => false,
        }
    }

    /// Laengste Pause in ms, die die Art ohne Ausgang laufen kann, bevor ihre Fahne wieder
    /// hoerbar wird: die Delay Zeit (hoechstens 2 s), die Hall Vorverzoegerung (200 ms), die
    /// Verzoegerung von Chorus und Flanger (30 ms). Alle anderen antworten sofort.
    fn silent_gap_ms(&self) -> f32 {
        match self {
            Self::Delay(_) => DELAY_MAX_MS,
            Self::Reverb(_) => REVERB_PREDELAY_MAX_MS,
            Self::Chorus(_) | Self::Flanger(_) => MOD_DELAY_MAX_MS,
            Self::Rack(_, fx, _) => fx.silent_gap_ms(),
            Self::Loudness(fx) => fx.silent_gap_ms(),
            Self::External(_) => EXTERNAL_GAP_MS,
            _ => 0.0,
        }
    }

    /// Loescht den Zustand (Fahnen, Filterspeicher), auch den Trockenweg.
    fn reset(&mut self) {
        self.reset_effect();
        if let Some(dry) = self.dry_mut() {
            dry.clear();
        }
    }

    /// Loescht nur den Zustand des Effekts, der Trockenweg laeuft weiter.
    fn reset_effect(&mut self) {
        match self {
            Self::Eq(fx) => fx.reset(),
            Self::Delay(fx) => fx.reset(),
            Self::Reverb(fx) => fx.reset(),
            Self::Limiter(fx, _) => fx.reset(),
            Self::Compressor(fx) => fx.reset(),
            Self::Chorus(fx) => fx.reset(),
            Self::Flanger(fx) => fx.reset(),
            Self::Phaser(fx) => fx.reset(),
            Self::Saturation(fx) => fx.reset(),
            Self::Bitcrusher(fx) => fx.reset(),
            Self::Gate(fx) => fx.reset(),
            Self::DeEsser(fx) => fx.reset(),
            Self::Denoise(fx, _) => fx.reset(),
            Self::Rack(_, fx, _) => fx.reset(),
            Self::Loudness(_) => {}
            Self::External(fx) => fx.all_notes_off(),
        }
    }

    /// Setzt einen Parameter, `param` ist schon gegen `param_count` geprueft.
    fn set_param(&mut self, param: u8, value: f32) -> bool {
        match self {
            Self::Eq(eq) => {
                if let Some(band) = param.checked_sub(15) {
                    eq.set_enabled(usize::from(band), value >= 0.5);
                } else {
                    let index = usize::from(param / 3);
                    let Some(mut b) = eq.band(index) else {
                        return false;
                    };
                    match param % 3 {
                        0 => b.freq = value,
                        1 => b.q = value,
                        _ => b.gain_db = value,
                    }
                    eq.set_band(index, b);
                }
            }
            Self::Delay(d) => match param {
                0 => d.set_time_ms(value),
                1 => d.set_feedback(value),
                2 => d.set_mix(value),
                3 => d.set_ping_pong(value >= 0.5),
                _ => d.set_damping_hz(value),
            },
            Self::Reverb(r) => match param {
                0 => r.set_room_size(value),
                1 => r.set_damping(value),
                2 => r.set_width(value),
                3 => r.set_mix(value),
                _ => r.set_predelay_ms(value),
            },
            Self::Limiter(l, _) => match param {
                0 => l.set_ceiling_db(value),
                _ => l.set_release_ms(value),
            },
            Self::Compressor(c) => match param {
                0 => c.set_threshold_db(value),
                1 => c.set_ratio(value),
                2 => c.set_knee_db(value),
                3 => c.set_attack_ms(value),
                4 => c.set_release_ms(value),
                5 => c.set_makeup_db(value),
                6 => c.set_mix(value),
                7 => c.set_auto_release(value >= 0.5),
                8 => c.set_auto_makeup(value >= 0.5),
                9 => c.set_detector(if value >= 0.5 {
                    DetectorMode::Rms
                } else {
                    DetectorMode::Peak
                }),
                10 => c.set_sidechain_hpf_hz(value),
                _ => c.set_stereo_link(value),
            },
            Self::Chorus(c) => match param {
                0 => c.set_rate_hz(value),
                1 => c.set_depth(value),
                2 => c.set_delay_ms(value),
                3 => c.set_feedback(value),
                4 => c.set_mix(value),
                5 => c.set_spread(value),
                _ => c.set_voices(value.round() as usize),
            },
            Self::Flanger(f) => match param {
                0 => f.set_rate_hz(value),
                1 => f.set_depth(value),
                2 => f.set_delay_ms(value),
                3 => f.set_feedback(value),
                4 => f.set_mix(value),
                _ => f.set_stereo_offset(value),
            },
            Self::Phaser(p) => match param {
                0 => p.set_rate_hz(value),
                1 => p.set_depth(value),
                2 => p.set_center_hz(value),
                3 => p.set_feedback(value),
                4 => p.set_mix(value),
                5 => p.set_stereo_offset(value),
                _ => p.set_stages(value.max(0.0) as usize),
            },
            Self::Saturation(s) => match param {
                0 => s.set_mode(match value.round() as i32 {
                    ..=0 => SaturationMode::Soft,
                    1 => SaturationMode::Hard,
                    2 => SaturationMode::Tube,
                    _ => SaturationMode::Fold,
                }),
                1 => s.set_drive_db(value),
                2 => s.set_output_db(value),
                3 => s.set_mix(value),
                4 => s.set_tone_hz(value),
                _ => s.set_oversampling(value >= 0.5),
            },
            Self::Bitcrusher(b) => match param {
                0 => b.set_bits(value),
                1 => b.set_rate_hz(value),
                _ => b.set_mix(value),
            },
            Self::Gate(g) => match param {
                0 => g.set_threshold_db(value),
                1 => g.set_range_db(value),
                2 => g.set_ratio(value),
                3 => g.set_attack_ms(value),
                4 => g.set_hold_ms(value),
                5 => g.set_release_ms(value),
                6 => g.set_hysteresis_db(value),
                7 => g.set_sidechain_hpf_hz(value),
                _ => g.set_sidechain_lpf_hz(value),
            },
            Self::DeEsser(d) => match param {
                0 => d.set_frequency_hz(value),
                1 => d.set_q(value),
                2 => d.set_filter(if value >= 0.5 {
                    DetectorFilter::HighPass
                } else {
                    DetectorFilter::BandPass
                }),
                3 => d.set_threshold_db(value),
                4 => d.set_ratio(value),
                5 => d.set_attack_ms(value),
                6 => d.set_release_ms(value),
                7 => d.set_mode(if value >= 0.5 {
                    DeEsserMode::Split
                } else {
                    DeEsserMode::Wideband
                }),
                _ => d.set_listen(value >= 0.5),
            },
            Self::Denoise(n, _) => match param {
                0 => n.set_strength(value),
                _ => n.set_protect_highs(value),
            },
            Self::Rack(_, fx, _) => fx.set_param(usize::from(param), value),
            Self::Loudness(fx) => fx.set_param(usize::from(param), value),
            Self::External(_) => return false,
        }
        true
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        match self {
            Self::Eq(fx) => fx.process(left, right),
            Self::Delay(fx) => fx.process(left, right),
            Self::Reverb(fx) => fx.process(left, right),
            Self::Limiter(fx, _) => fx.process(left, right),
            Self::Compressor(fx) => fx.process(left, right),
            Self::Chorus(fx) => fx.process(left, right),
            Self::Flanger(fx) => fx.process(left, right),
            Self::Phaser(fx) => fx.process(left, right),
            Self::Saturation(fx) => fx.process(left, right),
            Self::Bitcrusher(fx) => fx.process(left, right),
            Self::Gate(fx) => fx.process(left, right),
            Self::DeEsser(fx) => fx.process(left, right),
            Self::Denoise(fx, _) => fx.process(left, right),
            Self::Rack(_, fx, _) => fx.process(left, right),
            Self::Loudness(fx) => fx.process(left, right),
            Self::External(fx) => fx.process(left, right, None),
        }
    }
}

/// Der Regler eines Platzes, der die Latenz aendert.
#[derive(Clone, Copy)]
struct Switch {
    param: u8,
    /// Wert im Effekt.
    now: f32,
    /// Zuletzt gesetzter Wert, er wartet, solange er von `now` abweicht.
    want: f32,
}

/// Wie laut ein Effekt gerade gegen das Trockensignal steht.
#[derive(Clone, Copy)]
struct Mix {
    bypass: bool,
    /// Ob `wet` gerade den Eingang eines neuen Effekts einblendet statt seinen Ausgang.
    fresh: bool,
    /// Ob dabei das Trockensignal die Luecke fuellt. Nicht, wenn das ein Vorgaenger tut.
    alone: bool,
    /// Anteil des Effekts, 1 aktiv, 0 im Bypass, dazwischen laeuft die Ueberblendung.
    wet: Ramp,
    /// Frames, die ein latenter Effekt nach dem Bypass noch mitrechnet, bevor `wet` steigt.
    wet_wait: usize,
    /// Nur latente Effekte: 0 ist das Signal an seiner alten Stelle, 1 der verzoegerte Weg des
    /// Platzes.
    intro: Ramp,
    /// Frames, bis `intro` steigt.
    intro_wait: usize,
    /// Verzoegerung der alten Stelle, 0 bei einem neuen Effekt.
    intro_from: usize,
    /// Anteil des Eingangs, den ein latenter Effekt nach dem Start bekommt.
    feed: Ramp,
    /// Derselbe Anteil am Ausgang des verzoegerten Wegs, den Rest fuellt das Trockensignal.
    fed: Ramp,
    /// Frames, bis `fed` steigt.
    fed_wait: usize,
    /// Anteil des Effekts beim Umschalten der Latenz, 0 ist der Trockenweg.
    duck: Ramp,
}

impl Mix {
    /// Ohne laufende Blende, `fade` ist die Laenge der naechsten.
    fn new(bypass: bool, fade: u32) -> Self {
        Self {
            bypass,
            fresh: false,
            alone: true,
            wet: Ramp::new(if bypass { 0.0 } else { 1.0 }, fade),
            wet_wait: 0,
            intro: Ramp::new(1.0, fade),
            intro_wait: 0,
            intro_from: 0,
            feed: Ramp::new(1.0, fade),
            fed: Ramp::new(1.0, fade),
            fed_wait: 0,
            duck: Ramp::new(1.0, fade),
        }
    }

    /// Fuehrt den Eingang eines latenten Effekts weich ein. Ein harter Anfang kaeme aus seinen
    /// Leitungen erst wieder heraus, wenn er schon zu hoeren ist. Ist er nicht `alone`, fuellt ein
    /// Vorgaenger die Luecke.
    fn feed_in(&mut self, latency: usize, alone: bool) {
        for ramp in [&mut self.feed, &mut self.fed] {
            ramp.set_target(0.0);
            ramp.snap();
        }
        self.feed.set_target(1.0);
        self.fed_wait = latency;
        self.alone = alone;
    }

    /// Laesst das Signal um `from` verzoegert stehen, bis der Weg mit `from + added` gefuellt ist.
    fn hold_back(&mut self, from: usize, added: usize) {
        self.intro.set_target(0.0);
        self.intro.snap();
        self.intro_from = from;
        self.intro_wait = added;
        if added == 0 {
            self.intro.set_target(1.0);
        }
    }

    /// Ob das Signal an seiner Stelle angekommen ist.
    fn arrived(&self) -> bool {
        let fed = self.fed_wait == 0 && self.fed.is_settled();
        self.intro_wait == 0 && self.intro.is_settled() && fed
    }

    /// Ob das Signal auch ohne Latenz den Weg durch die Leitung braucht.
    fn in_transit(&self) -> bool {
        let ducked = !self.duck.is_settled() || self.duck.get() < 1.0;
        !self.arrived() || self.wet_wait > 0 || ducked
    }

    /// Ob der Effekt fertig im Bypass steht.
    fn is_off(&self) -> bool {
        self.bypass && self.wet.is_settled()
    }

    /// Zaehlt die Wartezeiten einen Frame weiter.
    fn count(&mut self) {
        for (wait, ramp) in [
            (&mut self.wet_wait, &mut self.wet),
            (&mut self.intro_wait, &mut self.intro),
            (&mut self.fed_wait, &mut self.fed),
        ] {
            if *wait > 0 {
                *wait -= 1;
                if *wait == 0 {
                    ramp.set_target(1.0);
                }
            }
        }
    }
}

/// Ein Platz: keine oder eine Instanz.
struct InsertSlot {
    /// Der Vorgaenger, solange er ausblendet.
    leaving: Option<Leaving>,
    fx: Option<Box<InsertFx>>,
    /// Spurindex der Schluesselquelle, nur fuer Kompressor und Gate.
    sidechain: Option<usize>,
    mix: Mix,
    switch: Option<Switch>,
}

impl InsertSlot {
    fn latency(&self) -> usize {
        self.fx.as_deref().map_or(0, InsertFx::latency_samples)
    }

    /// Ob ein Wert auf das Umschalten der Latenz wartet.
    fn is_switching(&self) -> bool {
        self.switch.is_some_and(|s| s.now != s.want)
    }

    /// Blendet vor dem Umschalten auf den Trockenweg, ohne wartenden Wert wieder zurueck. Ein
    /// neuer Effekt blendet erst fertig ein.
    fn aim_duck(&mut self) {
        if !self.is_switching() {
            self.mix.duck.set_target(1.0);
        } else if self.mix.arrived() && !self.mix.fresh {
            self.mix.duck.set_target(0.0);
        }
    }

    /// Gibt den wartenden Wert an den Effekt, wenn dieser nicht mehr zu hoeren ist.
    fn commit_switch(&mut self) -> bool {
        let silent = self.mix.duck.is_settled() && self.mix.duck.get() == 0.0;
        if !(silent && self.mix.arrived() && self.is_switching()) {
            return false;
        }
        let old = self.latency();
        self.apply_switch();
        let new = self.latency();
        self.mix.duck.set_target(1.0);
        self.mix.duck.snap();
        if self.mix.wet_wait > 0 {
            self.mix.wet_wait = new.max(1);
        }
        self.mix.hold_back(old, new.saturating_sub(old));
        true
    }

    fn apply_switch(&mut self) {
        if let (Some(s), Some(fx)) = (self.switch.as_mut(), self.fx.as_deref_mut()) {
            fx.set_param(s.param, s.want);
            s.now = s.want;
        }
    }

    /// Nimmt den Effekt aus dem Platz, in einem laufenden (`primed`) blendet er mit seinem Stand
    /// aus. Liefert, was sofort frei wird, und ob der Ausgang springen kann.
    fn retire(&mut self, primed: bool, fade: u32) -> (Option<Box<InsertFx>>, bool) {
        let mix = self.mix;
        self.mix = Mix::new(mix.bypass, fade);
        let sidechain = self.sidechain.take();
        self.switch = None;
        let Some(old) = self.fx.take() else {
            return (None, false);
        };
        let silent = mix.is_off() && !mix.in_transit() && old.latency_samples() == 0;
        if !primed || silent {
            return (Some(old), false);
        }
        if matches!(*old, InsertFx::External(_)) {
            return (Some(old), true);
        }
        // Ein Messgeraet hat nichts, was ausblenden koennte.
        if matches!(*old, InsertFx::Loudness(_)) {
            return (Some(old), false);
        }
        // Ist der Vorgaenger noch voll zu hoeren, war dieser hier es nie.
        let working = self.leaving.as_mut().filter(|b| b.left == fade as usize);
        if let Some(before) = working {
            before.wait = 0;
            return (Some(old), false);
        }
        // Blendet schon einer aus, hoert er jetzt auf.
        let before = self.leaving.replace(Leaving {
            fx: old,
            sidechain,
            mix,
            wait: 0,
            left: fade as usize,
            seen: usize::MAX,
        });
        let jumps = before.as_ref().is_some_and(|b| b.left > 0);
        (before.map(|b| b.fx), jumps)
    }
}

/// Ein ersetzter oder entfernter Effekt, der noch ausblendet.
struct Leaving {
    fx: Box<InsertFx>,
    sidechain: Option<usize>,
    /// Seine eigenen Blenden laufen weiter.
    mix: Mix,
    /// Frames, die er noch allein zu hoeren ist, bis der neue Effekt etwas liefert.
    wait: usize,
    /// Laenge der Blende danach, die noch uebrig ist.
    left: usize,
    /// `rest` beim letzten Abholen. Ohne Fortschritt laeuft die Kette nicht mehr.
    seen: usize,
}

impl Leaving {
    /// Frames, die er noch zu hoeren ist.
    fn rest(&self) -> usize {
        self.wait + self.left
    }
}

/// Blendet vom Ausgang des alten Effekts auf den des Platzes, `fade` ist die Laenge der Blende.
fn fade_out_old(
    leaving: &mut Option<Leaving>,
    fade: usize,
    (left, right): (&mut [f32], &mut [f32]),
    (old_l, old_r): (&[f32], &[f32]),
) {
    let Some(old) = leaving.as_mut() else {
        return;
    };
    let new = left.iter_mut().zip(right.iter_mut());
    for ((l, r), (&ol, &or)) in new.zip(old_l.iter().zip(old_r)) {
        if old.wait > 0 {
            old.wait -= 1;
            (*l, *r) = (ol, or);
            continue;
        }
        if old.left == 0 {
            break;
        }
        old.left -= 1;
        let g = ease(1.0 - old.left as f32 / fade.max(1) as f32);
        *l = crossfade(ol, *l, g);
        *r = crossfade(or, *r, g);
    }
}

/// Trockensignal und verzoegertes Trockensignal eines Stuecks.
struct Scratch {
    dry_l: [f32; FADE_BLOCK],
    dry_r: [f32; FADE_BLOCK],
    late_l: [f32; FADE_BLOCK],
    late_r: [f32; FADE_BLOCK],
}

/// Feste Kette von `INSERT_SLOTS` Plaetzen. Die Plaetze sind leer angelegt, Instanzen kommen
/// ueber `install`.
pub struct InsertChain {
    slots: [InsertSlot; INSERT_SLOTS],
    sample_rate: f32,
    /// Puffer der laufenden Ueberblendungen.
    scratch: Scratch,
    /// Ausgang eines ausblendenden Effekts, so lang wie ein Stueck der Engine.
    old_l: Box<[f32]>,
    old_r: Box<[f32]>,
    declick: Declick,
    /// Ob schon ein Frame verarbeitet wurde. Bis dahin schaltet der Bypass ohne Ueberblendung.
    primed: bool,
    /// Die Analyse Sonde, wenn ein Fenster einen Platz dieser Kette anfordert (ADR 0050).
    probe: Option<Box<Probe>>,
    /// Meldet Absenkung und Tonhoehe der Plaetze, `None` ausserhalb einer Engine (ADR 0067, 0070).
    reduction: Option<ReductionWriter>,
}

impl InsertChain {
    /// Baut eine leere Kette, hier wird nichts Grosses allokiert.
    pub fn new(sample_rate: f32) -> Self {
        let fade = ramp_len(crate::engine::PARAM_RAMP_MS / 1000.0, sample_rate);
        Self {
            slots: std::array::from_fn(|_| InsertSlot {
                leaving: None,
                fx: None,
                sidechain: None,
                mix: Mix::new(false, fade),
                switch: None,
            }),
            sample_rate,
            scratch: Scratch {
                dry_l: [0.0; FADE_BLOCK],
                dry_r: [0.0; FADE_BLOCK],
                late_l: [0.0; FADE_BLOCK],
                late_r: [0.0; FADE_BLOCK],
            },
            old_l: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            old_r: vec![0.0; NOTE_BLOCK].into_boxed_slice(),
            declick: Declick {
                len: fade,
                ..Declick::default()
            },
            primed: false,
            probe: None,
            reduction: None,
        }
    }

    /// Meldet ab jetzt Absenkung und Tonhoehe der Plaetze an `writer`. Beim Bau der Engine.
    pub(crate) fn report_reduction(&mut self, writer: Option<ReductionWriter>) {
        self.reduction = writer;
    }

    /// Setzt die Analyse Sonde in diese Kette, nur ein Zeigertausch. Gibt eine schon sitzende
    /// Sonde zurueck.
    pub(crate) fn attach_probe(&mut self, probe: Box<Probe>) -> Option<Box<Probe>> {
        self.probe.replace(probe)
    }

    /// Nimmt die Analyse Sonde aus dieser Kette.
    pub(crate) fn detach_probe(&mut self) -> Option<Box<Probe>> {
        self.probe.take()
    }

    /// Art des Platzes, `None` bei leerem Platz oder Index ausserhalb.
    pub fn kind(&self, slot: usize) -> Option<InsertKind> {
        self.slots
            .get(slot)
            .and_then(|s| s.fx.as_deref())
            .map(InsertFx::kind)
    }

    /// Ob die Kette das Signal gerade nicht anfasst: kein Platz belegt oder alle belegten fertig
    /// im Bypass und ohne Latenz. Dann ist `process` bitgleich und muss fuer Stille nicht laufen.
    pub fn is_idle(&self) -> bool {
        !self.declick.active()
            && self.slots.iter().all(|s| {
                let still = s.mix.is_off() && s.latency() == 0;
                let still = still && !s.mix.in_transit() && !s.is_switching();
                s.leaving.is_none() && (s.fx.is_none() || still)
            })
    }

    /// Ob ein Effekt gerade mit weniger als seiner groessten Latenz laeuft: jemand hat ihn zum
    /// Mithoeren umgeschaltet.
    pub(crate) fn is_live(&self) -> bool {
        let fx = self.slots.iter().filter_map(|s| s.fx.as_deref());
        fx.into_iter().any(|fx| match fx {
            InsertFx::Rack(_, fx, _) => fx.latency_samples() < fx.max_latency_samples(),
            _ => false,
        })
    }

    /// Verzoegerung der ganzen Kette in Frames, Plaetze im Bypass zaehlen mit.
    pub fn latency(&self) -> usize {
        self.slots.iter().map(InsertSlot::latency).sum()
    }

    /// Latenz der Plaetze bis einschliesslich `slot`.
    pub(crate) fn latency_through(&self, slot: usize) -> usize {
        let slots = self.slots.iter().take(slot.saturating_add(1));
        slots.map(InsertSlot::latency).sum()
    }

    /// Merkt, dass die Kette zur laufenden Wiedergabe gehoert, auch wenn sie gerade nichts
    /// verarbeitet (leer oder ganz umgangen). Danach blendet der Bypass ueber statt zu schalten,
    /// sonst knackte das Zurueckschalten eines Effekts, der von Anfang an umgangen war.
    pub fn prime(&mut self) {
        self.primed = true;
    }

    /// Summe der Pausen aller arbeitenden Plaetze in ms, die die Kette ohne Ausgang laufen kann,
    /// bevor eine Fahne wieder hoerbar wird (Delays in Reihe addieren sich). Kein Speicher, nur
    /// ein Gang ueber die Plaetze.
    pub fn silent_gap_ms(&self) -> f32 {
        let gaps: f32 = self
            .slots
            .iter()
            .filter(|s| !s.mix.is_off())
            .filter_map(|s| s.fx.as_deref())
            .map(InsertFx::silent_gap_ms)
            .sum();
        // Was noch in den Leitungen latenter Plaetze steckt, kommt erst nach ihrer Latenz.
        gaps + self.latency() as f32 * 1000.0 / self.sample_rate.max(1.0)
    }

    /// Vergisst den Ausgleich eines Pegelsprungs, fuer Ketten, die zu keiner Spur gehoeren: ihr
    /// letzter Ausgang stammt von einer Spur, die es nicht mehr gibt.
    pub(crate) fn forget_declick(&mut self) {
        self.declick.reset();
    }

    /// Loescht den Zustand aller Effekte ohne grosse Puffer (Huellkurven von Kompressor, Gate,
    /// Limiter und De Esser, Filterspeicher). Billig, ohne Allokation.
    pub fn reset_light(&mut self) {
        self.declick.reset();
        for fx in self.slots.iter_mut().filter_map(|s| s.fx.as_deref_mut()) {
            if !fx.has_buffers() {
                fx.reset();
            }
        }
    }

    /// Loescht den Zustand der Effekte mit grossen Puffern (Delay, Hall, Chorus, Flanger). Ohne
    /// Allokation, aber teuer: es fuellt die Puffer mit Nullen.
    pub fn reset_buffers(&mut self) {
        for fx in self.slots.iter_mut().filter_map(|s| s.fx.as_deref_mut()) {
            if fx.has_buffers() {
                fx.reset();
            }
        }
    }

    /// Ob der Platz im Bypass steht.
    pub fn bypassed(&self, slot: usize) -> bool {
        self.slots.get(slot).is_some_and(|s| s.mix.bypass)
    }

    /// Setzt eine fertig gebaute Instanz in den Platz, nur ein Zeigertausch ohne Allokation.
    /// Gibt zurueck, was nicht mehr gebraucht wird und ausserhalb des Audio Threads
    /// freizugeben ist: die alte Instanz, oder die neue selbst bei unbekanntem Platz und bei
    /// gleicher Art (dann bleibt die laufende Instanz mit ihren Parametern). Der Bypass bleibt.
    pub fn install(&mut self, slot: usize, fx: Box<InsertFx>) -> Option<Box<InsertFx>> {
        let Some(s) = self.slots.get_mut(slot) else {
            return Some(fx);
        };
        if s.fx.as_ref().is_some_and(|old| old.kind() == fx.kind()) {
            return Some(fx);
        }
        // Eine neue Art ist eine frische Instanz, eine alte Quelle gilt nicht mehr.
        let (old, jumps) = s.retire(self.primed, self.declick.len);
        self.declick.pending |= jumps;
        let latency = fx.latency_samples();
        s.switch = fx.latency_switch();
        s.fx = Some(fx);
        // In einer laufenden Kette faengt die Leitung leer an: erst fuellen, dann blenden. So lange
        // arbeitet der Vorgaenger weiter, ohne ihn bleibt das Trockensignal.
        let fade = self.declick.len as usize;
        let working = s.leaving.as_mut().filter(|old| old.left == fade);
        if latency > 0 {
            if self.primed {
                s.mix.feed_in(latency, working.is_none());
            }
            if let Some(old) = working {
                old.wait = latency;
            } else if self.primed {
                s.mix.hold_back(0, latency);
            }
        } else if self.primed && !s.mix.bypass {
            s.mix.wet.set_target(0.0);
            s.mix.wet.snap();
            s.mix.wet.set_target(1.0);
            s.mix.fresh = true;
            s.mix.alone = working.is_none();
        }
        old
    }

    /// Leert den Platz. Gibt zurueck, was sofort frei wird, eine hoerbare Instanz blendet erst aus
    /// und kommt dann ueber [`Self::take_left`].
    pub fn clear(&mut self, slot: usize) -> Option<Box<InsertFx>> {
        let s = self.slots.get_mut(slot)?;
        let (old, jumps) = s.retire(self.primed, self.declick.len);
        self.declick.pending |= jumps;
        old
    }

    /// Ob noch ein ersetzter oder entfernter Effekt auf [`Self::take_left`] wartet.
    pub fn is_leaving(&self) -> bool {
        self.slots.iter().any(|s| s.leaving.is_some())
    }

    /// Holt einen Effekt ab, der fertig ausgeblendet ist und ausserhalb des Audio Threads
    /// freizugeben ist. Je Block nach der Rechnung rufen, bis `None` kommt. Rechnet die Kette
    /// zwischen zwei Bloecken nicht, kommt er auch ohne Blende zurueck.
    pub fn take_left(&mut self) -> Option<Box<InsertFx>> {
        self.slots
            .iter_mut()
            .find(|s| {
                s.leaving
                    .as_ref()
                    .is_some_and(|l| l.left == 0 || l.seen == l.rest())
            })
            .and_then(|s| s.leaving.take())
            .map(|l| l.fx)
    }

    /// Merkt fuer [`Self::take_left`], wie weit die Blenden in diesem Block kamen.
    pub(crate) fn mark_leaving(&mut self) {
        for l in self.slots.iter_mut().filter_map(|s| s.leaving.as_mut()) {
            l.seen = l.rest();
        }
    }

    /// Setzt die Schluesselquelle eines Kompressor, Gate oder Plugin Platzes. `None` loest sie und gilt fuer jeden
    /// bekannten Platz, eine Quelle nimmt nur ein Platz mit Kompressor, Gate oder Plugin an. Ob die Spur existiert,
    /// prueft der Aufrufer. Liefert `true`, wenn der Wert gilt.
    pub fn set_sidechain(&mut self, slot: usize, source: Option<usize>) -> bool {
        if source.is_some()
            && !matches!(
                self.kind(slot),
                Some(InsertKind::Compressor | InsertKind::Gate | InsertKind::External(_))
            )
        {
            return false;
        }
        let Some(s) = self.slots.get_mut(slot) else {
            return false;
        };
        s.sidechain = source;
        true
    }

    /// Schluesselquelle des Platzes, `None` ohne Quelle oder bei Index ausserhalb.
    pub fn sidechain(&self, slot: usize) -> Option<usize> {
        self.slots.get(slot).and_then(|s| s.sidechain)
    }

    /// Bequemer Weg fuer Offline Code und Tests: baut die Instanz selbst und gibt die alte
    /// frei. Allokiert, also nicht im Audio Thread.
    pub fn set_kind(&mut self, slot: usize, kind: Option<InsertKind>) {
        let old = match kind {
            Some(k) => self.install(slot, Box::new(InsertFx::new(k, self.sample_rate))),
            None => self.clear(slot),
        };
        drop(old);
    }

    /// Schaltet den Bypass mit Ueberblendung (siehe Moduldoku). Stand der Effekt schon still,
    /// startet er beim Zurueckschalten mit leerem Zustand, damit keine alte Fahne wieder
    /// auftaucht. Lief die Ueberblendung noch, blendet er mit seinem Zustand zurueck.
    pub fn set_bypass(&mut self, slot: usize, bypass: bool) {
        let primed = self.primed;
        if let Some(s) = self.slots.get_mut(slot) {
            let resumes = s.mix.bypass && !bypass && s.mix.wet.is_settled();
            if std::mem::take(&mut s.mix.fresh) {
                // Ab hier blendet der Ausgang, eine Fahne darin koennte springen.
                self.declick.pending = true;
            }
            s.mix.bypass = bypass;
            if bypass {
                if let Some(InsertFx::External(fx)) = s.fx.as_deref_mut() {
                    fx.all_notes_off();
                }
                s.mix.wet_wait = 0;
                s.mix.wet.set_target(0.0);
            } else if resumes && let Some(fx) = s.fx.as_deref_mut() {
                fx.reset_effect();
                let latency = fx.latency_samples();
                if primed && latency > 0 {
                    // Erst so lange mitrechnen, wie der Effekt verzoegert, dann ueberblenden.
                    s.mix.wet_wait = latency;
                    s.mix.feed_in(latency, true);
                } else {
                    s.mix.wet.set_target(1.0);
                }
            } else if s.mix.wet_wait == 0 {
                s.mix.wet.set_target(1.0);
            }
            if !primed || s.fx.is_none() {
                s.mix.wet.snap();
            }
        }
    }

    fn externals(&mut self) -> impl Iterator<Item = (&mut ExternalInsert, bool)> {
        self.slots
            .iter_mut()
            .filter_map(|s| match s.fx.as_deref_mut() {
                Some(InsertFx::External(fx)) => Some((fx, s.mix.bypass)),
                _ => None,
            })
    }

    /// Ob ein fremdes Instrument in der Kette steckt, auch im Bypass.
    pub(crate) fn has_instrument(&self) -> bool {
        self.slots
            .iter()
            .any(|s| matches!(s.fx.as_deref(), Some(InsertFx::External(fx)) if fx.takes_notes()))
    }

    /// Gibt eine Note an das fremde Instrument der Kette. `false`, wenn sie keines hat, dann ist
    /// das eingebaute Instrument dran. Ein Instrument im Bypass schweigt, es nimmt nur noch das
    /// Ende von Noten.
    pub(crate) fn external_note(&mut self, note: ExternalNote) -> bool {
        let Some((fx, bypass)) = self.externals().find(|(fx, _)| fx.takes_notes()) else {
            return false;
        };
        if !(note.on && bypass) {
            fx.note(note);
        }
        true
    }

    /// Gibt einen Regler der Tastatur an das fremde Instrument der Kette, auch im Bypass: danach
    /// muss das Rad stimmen.
    pub(crate) fn external_control(&mut self, control: ExternalControl) {
        if let Some((fx, _)) = self.externals().find(|(fx, _)| fx.takes_notes()) {
            fx.control(control);
        }
    }

    /// Laesst die Noten aller fremden Instanzen los.
    pub(crate) fn external_notes_off(&mut self) {
        self.externals().for_each(|(fx, _)| fx.all_notes_off());
    }

    /// Reicht den Stand der Wiedergabe an alle fremden Instanzen und an die Lautheitsmesser, zu
    /// denen das Signal um `late` Frames und die Latenz der Plaetze davor spaeter kommt.
    /// `transport` wird nur gerechnet, wenn es jemand braucht.
    pub(crate) fn set_transport(
        &mut self,
        transport: impl Fn() -> ExternalTransport,
        mut late: usize,
    ) {
        for s in &mut self.slots {
            let latency = s.latency();
            match s.fx.as_deref_mut() {
                Some(InsertFx::External(fx)) => fx.set_transport(transport()),
                Some(InsertFx::Loudness(fx)) => {
                    let t = transport();
                    let speed = if t.playing {
                        1.0 / t.samples_per_tick
                    } else {
                        0.0
                    };
                    fx.locate(t.ticks, speed, late);
                }
                _ => {}
            }
            late = late.saturating_add(latency);
        }
    }

    /// Ob eine fremde Instanz eine Note haelt. Ihr Ausgang darf dann auch laenger still sein.
    pub(crate) fn holds_notes(&self) -> bool {
        self.slots
            .iter()
            .any(|s| matches!(s.fx.as_deref(), Some(InsertFx::External(fx)) if fx.holds_notes()))
    }

    /// Setzt einen Parameter der Instanz im Platz, siehe Tabelle in der Moduldoku. Liefert
    /// `true`, wenn der Wert angenommen wurde.
    pub fn set_param(&mut self, slot: usize, param: u8, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let Some(s) = self.slots.get_mut(slot) else {
            return false;
        };
        let Some(fx) = s.fx.as_deref_mut() else {
            return false;
        };
        if param >= fx.kind().param_count() {
            return false;
        }
        match (&mut s.switch, &*fx) {
            (Some(switch), InsertFx::Rack(_, rack, _)) if switch.param == param => {
                let accepted = rack.params().get(usize::from(param));
                if let Some(value) = accepted.and_then(|p| p.accept(value)) {
                    switch.want = value;
                }
                // Vor dem ersten Frame ist nichts zu hoeren.
                if !self.primed {
                    s.apply_switch();
                }
                true
            }
            _ => fx.set_param(param, value),
        }
    }

    /// Schaltet die Latenz um, wo der Platz dafuer bereit ist. Liefert `true`, wenn sich eine
    /// geaendert hat: dann muss der Ausgleich vor dem naechsten Stueck neu rechnen.
    pub(crate) fn commit_switch(&mut self) -> bool {
        let mut done = false;
        for s in &mut self.slots {
            done |= s.commit_switch();
        }
        done
    }

    /// Ob ein Platz noch auf das Umschalten seiner Latenz wartet.
    pub(crate) fn is_switching(&self) -> bool {
        self.slots.iter().any(InsertSlot::is_switching)
    }

    /// Ob der Regler `param` im Platz die Latenz aendert. Eine Lane darf ihn nicht stellen: ein
    /// Export schneidet nur die Latenz des Anfangs ab.
    pub(crate) fn switches_latency(&self, slot: usize, param: u8) -> bool {
        let switch = self.slots.get(slot).and_then(|s| s.switch);
        switch.is_some_and(|s| s.param == param)
    }

    /// Setzt den Parameter `id` der fremden Instanz im Platz, normalisiert von 0 bis 1. `false` ohne
    /// Instanz oder wenn sie den Wert gerade nicht annimmt.
    pub(crate) fn set_external_param(&mut self, slot: usize, id: u32, value: f32) -> bool {
        match self.slots.get_mut(slot).and_then(|s| s.fx.as_deref_mut()) {
            Some(InsertFx::External(fx)) if value.is_finite() => {
                fx.set_param(id, value.clamp(0.0, 1.0))
            }
            _ => false,
        }
    }

    /// Schickt das Signal der Reihe nach durch alle Plaetze, die belegt und nicht (fertig) im Bypass
    /// sind. Eine leere Kette fasst die Puffer nicht an. Kompressor und Gate hoeren auf sein eigenes
    /// Eingangssignal.
    pub fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        // Solange einer ausblendet, reicht dessen Puffer nur fuer ein Stueck.
        let whole = left.len().max(right.len()).max(1);
        let step = if self.is_leaving() { NOTE_BLOCK } else { whole };
        for (l, r) in left.chunks_mut(step).zip(right.chunks_mut(step)) {
            self.process_keyed(l, r, &[], &[]);
        }
    }

    /// Wie `process` mit hoechstens `NOTE_BLOCK` Frames, ein Kompressor oder Gate mit Quelle hoert aber
    /// auf deren Schluessel: `key_l[i]` und
    /// `key_r[i]` sind die Kanaele der Spur `i` im selben Block (mindestens so lang wie `left`).
    /// Fehlt die Spur oder ist ihr Puffer zu kurz, hoeren sie auf sich selbst.
    pub fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key_l: &[Vec<f32>],
        key_r: &[Vec<f32>],
    ) {
        self.process_guided(left, right, (key_l, key_r), None);
    }

    /// Wie `process_keyed`, dazu die Leitmelodien.
    pub(crate) fn process_guided(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        (key_l, key_r): (&[Vec<f32>], &[Vec<f32>]),
        guides: Option<GuideView>,
    ) {
        let mut keys = TrackKeys {
            key_l,
            key_r,
            guides,
        };
        self.process_wired(left, right, &mut keys);
    }

    /// Wie `process`, Schluessel und weitere Ausgaenge der Plaetze laufen ueber `cables`.
    pub(crate) fn process_wired(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        cables: &mut impl Cables,
    ) {
        let n = left.len().min(right.len());
        let (Some(left), Some(right)) = (left.get_mut(..n), right.get_mut(..n)) else {
            return;
        };
        if n > 0 {
            self.primed = true;
        }
        // Latenz der Plaetze davor.
        let mut before = 0;
        let ms_per_sample = 1000.0 / self.sample_rate.max(1.0);
        let Self {
            slots,
            scratch,
            old_l,
            old_r,
            declick,
            probe,
            reduction,
            ..
        } = self;
        let fade = declick.len as usize;
        for (index, s) in slots.iter_mut().enumerate() {
            s.aim_duck();
            let late = before;
            before += s.latency();
            // Der Vorgaenger rechnet auf dem Eingang des Platzes, solange er ausblendet.
            let fading = s.leaving.as_ref().map_or(0, |old| old.rest().min(n));
            let (ol, _) = old_l.split_at_mut(fading.min(NOTE_BLOCK));
            let (or, _) = old_r.split_at_mut(fading.min(NOTE_BLOCK));
            if let Some(old) = s.leaving.as_mut().filter(|_| fading > 0) {
                for ((ol, or), (&l, &r)) in ol
                    .iter_mut()
                    .zip(or.iter_mut())
                    .zip(left.iter().zip(right.iter()))
                {
                    (*ol, *or) = (l, r);
                }
                let place = (index, old.sidechain, late);
                run_mixed(&mut old.fx, &mut old.mix, place, [ol, or], scratch, cables);
            }
            let Some(fx) = s.fx.as_deref_mut() else {
                fade_out_old(&mut s.leaving, fade, (left, right), (ol, or));
                continue;
            };
            // Die Sonde merkt sich den Eingang dieses Platzes und schreibt ihn nach dem Platz
            // zusammen mit dem Ausgang weg.
            let mut probed = probe.as_deref_mut().filter(|p| p.slot == index);
            if let Some(p) = probed.as_deref_mut() {
                p.capture_pre(left, right);
            }
            let place = (index, s.sidechain, late);
            run_mixed(
                fx,
                &mut s.mix,
                place,
                [&mut *left, &mut *right],
                scratch,
                cables,
            );
            fade_out_old(&mut s.leaving, fade, (left, right), (ol, or));
            if let Some(p) = probed {
                p.write_post(left, right);
            }
            if let Some(writer) = reduction {
                writer.report_delay(index, fx.latency_samples() as f32 * ms_per_sample);
            }
            if !s.mix.bypass
                && let Some(writer) = reduction
            {
                if let Some(db) = fx.reduction_db() {
                    writer.report(index, db);
                }
                if let Some(reading) = fx.pitch_reading() {
                    writer.report_pitch(index, &reading);
                }
            }
        }
        declick.process(left, right);
    }
}

/// Was ein Platz ausser dem Signal seiner Spur bekommt und abgibt. `range` sind die Frames des
/// Stuecks im laufenden Block.
pub(crate) trait Cables {
    /// Schluessel fuer den Platz, `sidechain` ist dessen eigene Quelle ([`InsertChain::sidechain`]).
    fn key(
        &self,
        slot: usize,
        sidechain: Option<usize>,
        range: Range<usize>,
    ) -> Option<(&[f32], &[f32])>;
    /// Leitmelodien fuer die Kette (ADR 0075), `None` ohne.
    fn guides(&self) -> Option<GuideView<'_>> {
        None
    }
    /// Nimmt die weiteren Ausgaenge der Instanz im Platz ab, direkt nach ihrem Stueck.
    fn take_taps(&mut self, _slot: usize, _range: Range<usize>, _fx: &mut ExternalInsert) {}
    /// Blendet sie danach mit `gains` wie den Haupt Ausgang des Platzes, ein Wert je Frame.
    fn fade_taps(&mut self, _slot: usize, _range: Range<usize>, _gains: &[f32]) {}
}

/// Schluessel aus den Kanaelen der Spuren des Testmusters.
struct TrackKeys<'a> {
    key_l: &'a [Vec<f32>],
    key_r: &'a [Vec<f32>],
    guides: Option<GuideView<'a>>,
}

impl Cables for TrackKeys<'_> {
    fn guides(&self) -> Option<GuideView<'_>> {
        self.guides
    }

    fn key(
        &self,
        _slot: usize,
        sidechain: Option<usize>,
        range: Range<usize>,
    ) -> Option<(&[f32], &[f32])> {
        let source = sidechain?;
        Some((
            self.key_l.get(source)?.get(range.clone())?,
            self.key_r.get(source)?.get(range)?,
        ))
    }
}

/// Fuehrt einen Effekt ueber `left` und `right` aus. Ein Kompressor oder Gate mit Quelle hoert
/// auf deren Schluessel ab Frame `offset` des Blocks, fehlt die Spur oder ist ihr Puffer zu kurz,
/// hoert er auf sich selbst. Ein Plugin bekommt den Schluessel an seinen Sidechain Eingang.
/// `late` ist die Latenz der Plaetze davor, um sie kommen die Noten einer Leitmelodie spaeter.
fn run_fx(
    fx: &mut InsertFx,
    (slot, sidechain, late): (usize, Option<usize>, usize),
    left: &mut [f32],
    right: &mut [f32],
    cables: &mut impl Cables,
    offset: usize,
) {
    let range = offset..offset + left.len().min(right.len());
    let key = cables.key(slot, sidechain, range.clone());
    match (&mut *fx, key) {
        (InsertFx::Compressor(c), Some((kl, kr))) => c.process_sidechain(left, right, kl, kr),
        (InsertFx::Gate(g), Some((kl, kr))) => g.process_sidechain(left, right, kl, kr),
        (InsertFx::External(x), key) => {
            x.process(left, right, key);
            cables.take_taps(slot, range, x);
        }
        (InsertFx::Rack(_, x, _), _) => {
            let guides = x.cue_source().zip(cables.guides());
            match guides {
                Some((source, guides)) => {
                    let cue = guides.late(late).cue(source, offset);
                    x.process_cued(left, right, &cue);
                }
                None => x.process(left, right),
            }
        }
        _ => fx.process(left, right),
    }
}

/// Rechnet einen Effekt mit seinen laufenden Blenden gegen das Trockensignal.
fn run_mixed(
    fx: &mut InsertFx,
    mix: &mut Mix,
    place: (usize, Option<usize>, usize),
    [left, right]: [&mut [f32]; 2],
    scratch: &mut Scratch,
    cables: &mut impl Cables,
) {
    let n = left.len().min(right.len());
    // Ein Messgeraet aendert nichts, also gibt es nichts zu blenden: auch Einsetzen und Bypass
    // bleiben bitgleich.
    if let InsertFx::Loudness(meter) = fx {
        mix.fresh = false;
        mix.wet.set_target(if mix.bypass { 0.0 } else { 1.0 });
        mix.wet.snap();
        if !mix.bypass {
            meter.process(left, right);
        }
        return;
    }
    let latency = fx.latency_samples();
    let latent = latency > 0 || mix.in_transit();
    let mut done = 0;
    // Ein latenter Platz laeuft immer in Stuecken: sein Trockenweg haengt in der Leitung.
    while latent && done < n {
        let end = (done + FADE_BLOCK).min(n);
        let (Some(l), Some(r)) = (left.get_mut(done..end), right.get_mut(done..end)) else {
            break; // kann nicht vorkommen, end ist hoechstens n
        };
        let len = l.len();
        let (Some(dl), Some(dr), Some(wl), Some(wr)) = (
            scratch.dry_l.get_mut(..len),
            scratch.dry_r.get_mut(..len),
            scratch.late_l.get_mut(..len),
            scratch.late_r.get_mut(..len),
        ) else {
            break; // wie oben, ein Stueck ist hoechstens FADE_BLOCK lang
        };
        dl.copy_from_slice(l);
        dr.copy_from_slice(r);
        if let Some(dry) = fx.dry_mut() {
            dry.process([dl, dr], mix.intro_from, [wl, wr], latency);
        }
        if !mix.feed.is_settled() {
            for (l, r) in l.iter_mut().zip(r.iter_mut()) {
                let feed = ease(mix.feed.tick());
                *l *= feed;
                *r *= feed;
            }
        }
        // Fertig im Bypass steht der Effekt still.
        if !mix.is_off() {
            run_fx(fx, place, l, r, cables, done);
        }
        let mut gains = [0.0f32; FADE_BLOCK];
        for ((((l, r), (&dl, &dr)), (&wl, &wr)), gain) in l
            .iter_mut()
            .zip(r.iter_mut())
            .zip(dl.iter().zip(dr.iter()))
            .zip(wl.iter().zip(wr.iter()))
            .zip(gains.iter_mut())
        {
            let g = mix.wet.tick() * ease(mix.duck.tick());
            let h = ease(mix.intro.tick());
            *gain = g * h;
            let missing = 1.0 - ease(mix.fed.tick());
            if missing > 0.0 && mix.alone {
                *l += wl * missing;
                *r += wr * missing;
            }
            *l = crossfade(dl, crossfade(wl, *l, g), h);
            *r = crossfade(dr, crossfade(wr, *r, g), h);
            mix.count();
        }
        cables.fade_taps(place.0, done..end, &gains);
        done = end;
    }
    // Ueberblendung in Stuecken, so lang wie der Puffer fuer das Trockensignal.
    while done < n && !mix.wet.is_settled() {
        let end = (done + FADE_BLOCK).min(n);
        let (Some(l), Some(r)) = (left.get_mut(done..end), right.get_mut(done..end)) else {
            break; // kann nicht vorkommen, end ist hoechstens n
        };
        let (Some(dl), Some(dr)) = (
            scratch.dry_l.get_mut(..l.len()),
            scratch.dry_r.get_mut(..r.len()),
        ) else {
            break; // wie oben, ein Stueck ist hoechstens FADE_BLOCK lang
        };
        dl.copy_from_slice(l);
        dr.copy_from_slice(r);
        let mut gains = [0.0f32; FADE_BLOCK];
        for gain in gains.iter_mut().take(l.len()) {
            *gain = mix.wet.tick();
            if mix.fresh {
                *gain = ease(*gain);
            }
        }
        if mix.fresh {
            for ((l, r), g) in l.iter_mut().zip(r.iter_mut()).zip(&gains) {
                *l *= g;
                *r *= g;
            }
        } else {
            // Eine Leitung im Effekt gaebe einen harten Anfang des Eingangs erst nach ihrer Zeit
            // wieder, wenn die Blende laengst vorbei ist. Der Eingang eilt der Blende voraus, damit
            // der Pegel dabei kaum sinkt.
            for ((l, r), g) in l.iter_mut().zip(r.iter_mut()).zip(&gains) {
                let feed = g * (2.0 - g);
                *l *= feed;
                *r *= feed;
            }
        }
        run_fx(fx, place, l, r, cables, done);
        for (((l, r), (&dl, &dr)), &g) in l
            .iter_mut()
            .zip(r.iter_mut())
            .zip(dl.iter().zip(dr.iter()))
            .zip(&gains)
        {
            if mix.fresh {
                let dry = if mix.alone { 1.0 - g } else { 0.0 };
                *l += dl * dry;
                *r += dr * dry;
            } else {
                *l = crossfade(dl, *l, g);
                *r = crossfade(dr, *r, g);
            }
        }
        mix.fresh &= !mix.wet.is_settled();
        cables.fade_taps(place.0, done..end, &gains);
        done = end;
    }
    // Nach der Ueberblendung: im Bypass bleibt das Signal unberuehrt.
    if done < n
        && !mix.bypass
        && let (Some(l), Some(r)) = (left.get_mut(done..), right.get_mut(done..))
    {
        run_fx(fx, place, l, r, cables, done);
    }
}

/// Lineare Ueberblendung, `g` ist der Anteil des Effekts. Die Enden liefern genau eine Seite.
fn crossfade(dry: f32, wet: f32, g: f32) -> f32 {
    if g <= 0.0 {
        dry
    } else if g >= 1.0 {
        wet
    } else {
        dry + (wet - dry) * g
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine(freq: f32, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| (std::f32::consts::TAU * freq * i as f32 / SR).sin() * 0.5)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Verarbeitet `input` in Bloecken von 256 Frames, beide Kanaele gleich.
    fn run(chain: &mut InsertChain, input: &[f32]) -> Vec<f32> {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        for (bl, br) in l.chunks_mut(256).zip(r.chunks_mut(256)) {
            chain.process(bl, br);
        }
        l
    }

    #[test]
    fn empty_chain_is_bit_identical() {
        let mut chain = InsertChain::new(SR);
        let input = sine(440.0, 2048);
        let out = run(&mut chain, &input);
        assert!(
            input
                .iter()
                .zip(&out)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }

    #[test]
    fn eq_slot_cuts_its_band_only() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Eq));
        // Band 2 (Peak, 1500 Hz): param 6 Frequenz, 7 Q, 8 Gain.
        assert!(chain.set_param(0, 6, 1500.0));
        assert!(chain.set_param(0, 7, 2.0));
        assert!(chain.set_param(0, 8, -18.0));
        let at = |chain: &mut InsertChain, f: f32| {
            let out = run(chain, &sine(f, 9600));
            rms(&out[4800..])
        };
        let dry = rms(&sine(1500.0, 4800));
        let cut = at(&mut chain, 1500.0);
        assert!(cut < dry * 0.3, "Band nicht abgesenkt: {cut} gegen {dry}");
        let far = at(&mut chain, 100.0);
        let dry_far = rms(&sine(100.0, 4800));
        assert!((far / dry_far - 1.0).abs() < 0.1, "{far} gegen {dry_far}");
    }

    #[test]
    fn delay_slot_echoes_at_the_set_time() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(1, Some(InsertKind::Delay));
        assert!(chain.set_param(1, 0, 100.0)); // 100 ms = 4800 Frames
        assert!(chain.set_param(1, 1, 0.0)); // keine Rueckkopplung
        assert!(chain.set_param(1, 2, 1.0)); // nur Effekt
        let mut input = vec![0.0f32; 12_000];
        input[0] = 1.0;
        let out = run(&mut chain, &input);
        let peak =
            out.iter().enumerate().fold(
                (0, 0.0f32),
                |m, (i, v)| if v.abs() > m.1 { (i, v.abs()) } else { m },
            );
        assert!(peak.0.abs_diff(4800) <= 2, "Echo bei {}", peak.0);
        assert!(peak.1 > 0.4, "Echo zu leise: {}", peak.1);
        assert!(
            out[..4790].iter().all(|v| v.abs() < 1e-3),
            "Direktsignal bei Mischung 1"
        );
    }

    #[test]
    fn bypass_is_dry_and_resumes() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Delay));
        chain.set_param(0, 2, 1.0);
        chain.set_bypass(0, true);
        assert!(chain.bypassed(0));
        let input = sine(300.0, 1024);
        let out = run(&mut chain, &input);
        assert!(
            input
                .iter()
                .zip(&out)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        chain.set_bypass(0, false);
        let out = run(&mut chain, &input);
        assert!(
            input.iter().zip(&out).any(|(a, b)| a != b),
            "wirkt nach Bypass nicht"
        );
    }

    #[test]
    fn unknown_slots_params_and_values_are_ignored() {
        let mut chain = InsertChain::new(SR);
        // Leerer Platz nimmt nichts an.
        assert!(!chain.set_param(0, 0, 1.0));
        for kind in [
            InsertKind::Eq,
            InsertKind::Delay,
            InsertKind::Reverb,
            InsertKind::Limiter,
        ] {
            chain.set_kind(0, Some(kind));
            let n = kind.param_count();
            assert!(chain.set_param(0, n - 1, 0.5), "{kind:?} letzter Parameter");
            assert!(!chain.set_param(0, n, 0.5), "{kind:?} jenseits der Tabelle");
            assert!(!chain.set_param(0, u8::MAX, 0.5));
            assert!(!chain.set_param(0, 0, f32::NAN));
            assert!(!chain.set_param(0, 0, f32::INFINITY));
        }
        assert!(!chain.set_param(INSERT_SLOTS, 0, 0.5));
        chain.set_kind(INSERT_SLOTS, Some(InsertKind::Eq));
        chain.set_bypass(INSERT_SLOTS, true);
        assert_eq!(chain.kind(INSERT_SLOTS), None);
        assert!(!chain.bypassed(INSERT_SLOTS));
    }

    #[test]
    fn param_table_sizes() {
        assert_eq!(InsertKind::Eq.param_count(), 20);
        assert_eq!(InsertKind::Delay.param_count(), 5);
        assert_eq!(InsertKind::Reverb.param_count(), 5);
        assert_eq!(InsertKind::Limiter.param_count(), 2);
    }

    #[test]
    fn switching_kind_clears_state_and_keeps_bypass() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Delay));
        chain.set_param(0, 0, 50.0);
        chain.set_param(0, 2, 1.0);
        let mut burst = vec![0.0f32; 4800];
        burst[0] = 1.0;
        run(&mut chain, &burst);
        // Weg und zurueck: das Delay beginnt leer, die alte Fahne ist weg.
        chain.set_kind(0, Some(InsertKind::Eq));
        chain.set_kind(0, Some(InsertKind::Delay));
        let out = run(&mut chain, &vec![0.0f32; 4800]);
        // Nur waehrend der Blende von 10 ms ist die alte noch zu hoeren.
        assert!(out[480..].iter().all(|v| v.abs() < 1e-6));
        chain.set_bypass(0, true);
        chain.set_kind(0, None);
        assert!(chain.bypassed(0));
        assert_eq!(chain.kind(0), None);
    }

    #[test]
    fn install_returns_the_replaced_instance() {
        let mut chain = InsertChain::new(SR);
        let delay = Box::new(InsertFx::new(InsertKind::Delay, SR));
        assert!(chain.install(0, delay).is_none());
        assert_eq!(chain.kind(0), Some(InsertKind::Delay));
        let old = chain.install(0, Box::new(InsertFx::new(InsertKind::Eq, SR)));
        assert_eq!(old.map(|b| b.kind()), Some(InsertKind::Delay));
        assert_eq!(chain.kind(0), Some(InsertKind::Eq));
    }

    #[test]
    fn a_running_effect_comes_back_after_its_fade() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Delay));
        run(&mut chain, &sine(220.0, 1024));
        assert!(chain.clear(0).is_none(), "blendet noch aus");
        assert_eq!(chain.kind(0), None);
        assert!(!chain.is_idle());
        assert!(chain.take_left().is_none());
        chain.mark_leaving();
        run(&mut chain, &sine(220.0, 256));
        assert!(chain.take_left().is_none());
        chain.mark_leaving();
        run(&mut chain, &sine(220.0, 256));
        let old = chain.take_left().map(|fx| fx.kind());
        assert_eq!(old, Some(InsertKind::Delay));
        assert!(chain.is_idle() && !chain.is_leaving());
    }

    #[test]
    fn a_chain_that_stands_still_gives_the_old_effect_back_too() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Delay));
        run(&mut chain, &sine(220.0, 1024));
        assert!(chain.clear(0).is_none());
        assert!(chain.take_left().is_none());
        chain.mark_leaving();
        assert!(chain.take_left().is_some());
    }

    #[test]
    fn install_of_same_kind_keeps_the_old_instance() {
        let mut chain = InsertChain::new(SR);
        chain.install(0, Box::new(InsertFx::new(InsertKind::Delay, SR)));
        chain.set_param(0, 2, 1.0);
        let spare = chain.install(0, Box::new(InsertFx::new(InsertKind::Delay, SR)));
        assert_eq!(spare.map(|b| b.kind()), Some(InsertKind::Delay));
        // Die alte Instanz klingt weiter, ihr Parameter (Mischung 1) ist noch da.
        let mut burst = vec![0.0f32; 4800];
        burst[0] = 1.0;
        let out = run(&mut chain, &burst);
        assert!(out[0].abs() < 1e-3, "Direktsignal bei Mischung 1");
    }

    #[test]
    fn install_into_unknown_slot_hands_the_instance_back() {
        let mut chain = InsertChain::new(SR);
        let back = chain.install(INSERT_SLOTS, Box::new(InsertFx::new(InsertKind::Eq, SR)));
        assert_eq!(back.map(|b| b.kind()), Some(InsertKind::Eq));
    }

    #[test]
    fn clear_empties_the_slot_and_returns_the_instance() {
        let mut chain = InsertChain::new(SR);
        assert!(chain.clear(0).is_none());
        chain.install(0, Box::new(InsertFx::new(InsertKind::Reverb, SR)));
        let old = chain.clear(0);
        assert_eq!(old.map(|b| b.kind()), Some(InsertKind::Reverb));
        assert_eq!(chain.kind(0), None);
        assert!(chain.clear(INSERT_SLOTS).is_none());
    }

    /// Dokumentierte Bereiche (kleinster, groesster Wert) je Parameter der neuen Arten.
    const NEW_KINDS: [(InsertKind, &[(f32, f32)]); 9] = [
        (
            InsertKind::Compressor,
            &[
                (-80.0, 0.0),
                (1.0, 100.0),
                (0.0, 48.0),
                (0.01, 500.0),
                (1.0, 5000.0),
                (-24.0, 36.0),
                (0.0, 1.0),
                (0.0, 1.0),
                (0.0, 1.0),
                (0.0, 1.0),
                (0.0, 2000.0),
                (0.0, 1.0),
            ],
        ),
        (
            InsertKind::Chorus,
            &[
                (0.05, 10.0),
                (0.0, 1.0),
                (5.0, 30.0),
                (-0.8, 0.8),
                (0.0, 1.0),
                (0.0, 1.0),
                (2.0, 3.0),
            ],
        ),
        (
            InsertKind::Flanger,
            &[
                (0.01, 20.0),
                (0.0, 1.0),
                (0.2, 8.0),
                (-0.95, 0.95),
                (0.0, 1.0),
                (0.0, 1.0),
            ],
        ),
        (
            InsertKind::Phaser,
            &[
                (0.01, 20.0),
                (0.0, 1.0),
                (100.0, 8000.0),
                (-0.95, 0.95),
                (0.0, 1.0),
                (0.0, 1.0),
                (4.0, 12.0),
            ],
        ),
        (
            InsertKind::Saturation,
            &[
                (0.0, 3.0),
                (0.0, 40.0),
                (-24.0, 12.0),
                (0.0, 1.0),
                (200.0, 20_000.0),
                (0.0, 1.0),
            ],
        ),
        (
            InsertKind::Bitcrusher,
            &[(1.0, 24.0), (100.0, 192_000.0), (0.0, 1.0)],
        ),
        (
            InsertKind::Gate,
            &[
                (-80.0, 0.0),
                (0.0, 80.0),
                (1.0, 100.0),
                (0.01, 500.0),
                (0.0, 2000.0),
                (1.0, 5000.0),
                (0.0, 24.0),
                (0.0, 2000.0),
                (0.0, 20_000.0),
            ],
        ),
        (
            InsertKind::DeEsser,
            &[
                (1000.0, 16_000.0),
                (0.3, 10.0),
                (0.0, 1.0),
                (-60.0, 0.0),
                (1.0, 100.0),
                (0.01, 50.0),
                (1.0, 1000.0),
                (0.0, 1.0),
                (0.0, 1.0),
            ],
        ),
        (InsertKind::Denoise, &[(0.0, 1.0), (0.0, 1.0)]),
    ];

    fn noisy(n: usize) -> Vec<f32> {
        let mut seed = 12345u32;
        (0..n)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5;
                (std::f32::consts::TAU * 220.0 * i as f32 / SR).sin() * 0.8 + noise * 0.4
            })
            .collect()
    }

    #[test]
    fn new_kinds_have_the_documented_table_sizes() {
        for (kind, table) in NEW_KINDS {
            assert_eq!(usize::from(kind.param_count()), table.len(), "{kind:?}");
        }
        assert_eq!(InsertKind::Compressor.param_count(), 12);
    }

    #[test]
    fn new_kinds_process_and_stay_finite_at_every_bound() {
        for (kind, table) in NEW_KINDS {
            for extreme in 0..3 {
                let mut chain = InsertChain::new(SR);
                chain.set_kind(0, Some(kind));
                for (param, &(lo, hi)) in table.iter().enumerate() {
                    let value = match extreme {
                        0 => lo,
                        1 => hi,
                        // Weit ausserhalb: dsp klemmt.
                        _ => {
                            if param % 2 == 0 {
                                1e9
                            } else {
                                -1e9
                            }
                        }
                    };
                    assert!(chain.set_param(0, param as u8, value), "{kind:?} {param}");
                }
                let out = run(&mut chain, &noisy(9600));
                assert!(
                    out.iter().all(|v| v.is_finite() && v.abs() < 500.0),
                    "{kind:?} Variante {extreme} nicht endlich oder ueber +36 dB Ausgleich"
                );
                assert!(!chain.set_param(0, table.len() as u8, 0.5), "{kind:?}");
            }
        }
    }

    #[test]
    fn modulation_kinds_change_the_signal_at_full_mix() {
        let input = noisy(9600);
        for (kind, mix_param) in [
            (InsertKind::Chorus, 4),
            (InsertKind::Flanger, 4),
            (InsertKind::Phaser, 4),
        ] {
            let mut chain = InsertChain::new(SR);
            chain.set_kind(0, Some(kind));
            assert!(chain.set_param(0, mix_param, 1.0));
            let out = run(&mut chain, &input);
            let diff: f32 = input.iter().zip(&out).map(|(a, b)| (a - b).abs()).sum();
            assert!(diff > 10.0, "{kind:?} aendert nichts: {diff}");
        }
    }

    #[test]
    fn compressor_slot_reduces_a_loud_signal() {
        let input = sine(440.0, 9600);
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Compressor));
        assert!(chain.set_param(0, 0, -30.0));
        assert!(chain.set_param(0, 1, 10.0));
        assert!(chain.set_param(0, 3, 1.0));
        let out = run(&mut chain, &input);
        assert!(rms(&out[4800..]) < rms(&input[4800..]) * 0.5);
    }

    #[test]
    fn saturation_mode_param_picks_the_curve() {
        let input = sine(200.0, 4800);
        let peak = |mode: f32| {
            let mut chain = InsertChain::new(SR);
            chain.set_kind(0, Some(InsertKind::Saturation));
            chain.set_param(0, 0, mode);
            chain.set_param(0, 1, 30.0);
            chain.set_param(0, 4, 20_000.0);
            run(&mut chain, &input)
        };
        let hard = peak(1.0);
        assert!(hard.iter().all(|v| v.abs() <= 1.05), "Hard ueber 1");
        let fold = peak(3.0);
        let diff: f32 = hard.iter().zip(&fold).map(|(a, b)| (a - b).abs()).sum();
        assert!(diff > 10.0, "Fold klingt wie Hard");
    }

    #[test]
    fn bitcrusher_quantises_to_few_levels() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Bitcrusher));
        chain.set_param(0, 0, 2.0);
        chain.set_param(0, 1, 192_000.0);
        chain.set_param(0, 2, 1.0);
        let out = run(&mut chain, &sine(300.0, 4800));
        let mut levels: Vec<i32> = out[2400..]
            .iter()
            .map(|v| (v * 1000.0).round() as i32)
            .collect();
        levels.sort_unstable();
        levels.dedup();
        assert!(levels.len() <= 4, "zu viele Stufen: {}", levels.len());
    }

    fn scaled_sine(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        sine(freq, n).iter().map(|x| x * amp / 0.5).collect()
    }

    #[test]
    fn gate_slot_closes_a_quiet_signal_and_passes_a_loud_one() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Gate));
        assert!(chain.set_param(0, 0, -30.0));
        assert!(chain.set_param(0, 1, 40.0));
        let quiet = scaled_sine(1000.0, 0.001, 9600);
        let out = run(&mut chain, &quiet);
        assert!(rms(&out[4800..]) < rms(&quiet[4800..]) * 0.02);
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Gate));
        assert!(chain.set_param(0, 0, -30.0));
        let loud = scaled_sine(1000.0, 0.3, 9600);
        let out = run(&mut chain, &loud);
        assert!(rms(&out[4800..]) > rms(&loud[4800..]) * 0.95);
    }

    #[test]
    fn gate_slot_takes_a_key_and_deesser_does_not() {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Gate));
        chain.set_kind(1, Some(InsertKind::DeEsser));
        chain.set_kind(2, Some(InsertKind::Eq));
        assert!(chain.set_sidechain(0, Some(1)));
        assert!(!chain.set_sidechain(1, Some(1)));
        assert!(!chain.set_sidechain(2, Some(1)));
        assert_eq!(chain.sidechain(0), Some(1));
        assert_eq!(chain.sidechain(1), None);
    }

    #[test]
    fn gate_follows_the_key_of_another_track() {
        let n = 9600;
        let quiet = scaled_sine(1000.0, 0.001, n);
        let loud = scaled_sine(1000.0, 0.5, n);
        let silent = vec![0.0; n];
        let process = |key: &[f32]| {
            let mut chain = InsertChain::new(SR);
            chain.set_kind(0, Some(InsertKind::Gate));
            assert!(chain.set_param(0, 0, -30.0));
            assert!(chain.set_param(0, 1, 40.0));
            assert!(chain.set_sidechain(0, Some(1)));
            let (mut l, mut r) = (quiet.clone(), quiet.clone());
            let keys = vec![silent.clone(), key.to_vec()];
            chain.process_keyed(&mut l, &mut r, &keys, &keys);
            rms(&l[n / 2..]) / rms(&quiet[n / 2..])
        };
        assert!(process(&loud) > 0.95, "lauter Schluessel oeffnet");
        assert!(process(&silent) < 0.02, "stiller Schluessel haelt zu");
    }

    #[test]
    fn deesser_slot_reduces_highs_more_than_lows() {
        let gain = |freq: f32, listen: f32| {
            let mut chain = InsertChain::new(SR);
            chain.set_kind(0, Some(InsertKind::DeEsser));
            assert!(chain.set_param(0, 0, 7000.0));
            assert!(chain.set_param(0, 3, -30.0));
            assert!(chain.set_param(0, 4, 8.0));
            assert!(chain.set_param(0, 8, listen));
            let input = scaled_sine(freq, 0.3, 24_000);
            let out = run(&mut chain, &input);
            rms(&out[19_200..]) / rms(&input[19_200..])
        };
        assert!(gain(7000.0, 0.0) < 0.5, "7 kHz wird abgesenkt");
        assert!(gain(300.0, 0.0) > 0.95, "300 Hz bleibt");
        assert!(gain(300.0, 1.0) < 0.05, "Hoermodus gibt nur das Band aus");
    }

    #[test]
    fn denoise_slot_attenuates_noise_and_strength_controls_it() {
        let noise = |n: usize| -> Vec<f32> {
            let mut seed = 99u32;
            (0..n)
                .map(|_| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.1
                })
                .collect()
        };
        let level = |strength: f32| {
            let mut chain = InsertChain::new(SR);
            chain.set_kind(0, Some(InsertKind::Denoise));
            assert!(chain.set_param(0, 0, strength));
            let input = noise(4 * 48_000);
            let out = run(&mut chain, &input);
            let t = input.len() / 2;
            rms(&out[t..]) / rms(&input[t..])
        };
        let (off, half, full) = (level(0.0), level(0.5), level(1.0));
        assert!(off > 0.95, "Staerke 0 laesst durch: {off}");
        assert!(half < off && full < half, "{off} {half} {full}");
        assert!(full < 0.2, "voll: {full}");
    }

    fn max_step(x: &[f32]) -> f32 {
        x.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max)
    }

    /// Verarbeitet `input` (beide Kanaele gleich) in Bloecken von hoechstens `block` Frames,
    /// schaltet vor Frame `f` den Bypass von Platz 0 auf `bypass` und liefert links. Der
    /// Schluessel `key` liegt als Spur 1 an.
    fn run_switching(
        chain: &mut InsertChain,
        input: &[f32],
        key: &[f32],
        switches: &[(usize, bool)],
        block: usize,
    ) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        let mut pos = 0;
        let mut next = switches.iter().peekable();
        while pos < input.len() {
            while let Some(&(_, bypass)) = next.next_if(|(f, _)| *f <= pos) {
                chain.set_bypass(0, bypass);
            }
            let until = next.peek().map_or(input.len(), |(f, _)| *f);
            let end = until.min(pos + block).min(input.len());
            let keys = [vec![0.0; end - pos], key[pos..end].to_vec()];
            chain.process_keyed(&mut l[pos..end], &mut r[pos..end], &keys, &keys);
            pos = end;
        }
        l
    }

    /// Saettigung mit +12 dB Ausgang: das Effektsignal ist rund viermal so laut wie das
    /// trockene, beide sind glatt. Ein harter Bypass springt um bis zu 0.15.
    fn loud_saturation() -> InsertChain {
        let mut chain = InsertChain::new(SR);
        chain.set_kind(0, Some(InsertKind::Saturation));
        for (param, value) in [(0, 0.0), (1, 0.0), (2, 12.0), (3, 1.0), (5, 0.0)] {
            assert!(chain.set_param(0, param, value));
        }
        chain
    }

    /// Frames der Bypass Ueberblendung bei `SR`.
    const FADE: usize = (crate::engine::PARAM_RAMP_MS * SR / 1000.0) as usize;

    #[test]
    fn bypass_crossfades_without_a_jump_at_any_block_size() {
        // 50 Hz: Spitzen bei 240 + k * 960, dort ist der Unterschied am groessten.
        let input = scaled_sine(50.0, 0.05, 14_400);
        let silent = vec![0.0; input.len()];
        for block in [64usize, 256, 1000, 4096] {
            let mut chain = loud_saturation();
            let out = run_switching(
                &mut chain,
                &input,
                &silent,
                &[(5040, true), (9840, false)],
                block,
            );
            let step = max_step(&out);
            assert!(step < 0.003, "Block {block}: Sprung {step}");
            // Nach der Ueberblendung ist der Bypass bitgleich trocken.
            let dry = 5040 + FADE..9840;
            assert!(
                out[dry.clone()]
                    .iter()
                    .zip(&input[dry])
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "Block {block}: nicht trocken"
            );
            // Und danach wieder voll im Effekt.
            let wet = rms(&out[9840 + FADE + 960..]) / rms(&input[9840 + FADE + 960..]);
            assert!(wet > 3.5, "Block {block}: Effekt fehlt ({wet})");
        }
    }

    #[test]
    fn bypass_toggled_back_mid_fade_does_not_jump() {
        let input = scaled_sine(50.0, 0.05, 9600);
        let silent = vec![0.0; input.len()];
        let mut chain = loud_saturation();
        let out = run_switching(
            &mut chain,
            &input,
            &silent,
            &[(5040, true), (5040 + FADE / 3, false)],
            256,
        );
        let step = max_step(&out);
        assert!(step < 0.003, "Sprung {step}");
    }

    #[test]
    fn keyed_bypass_fade_does_not_depend_on_block_size() {
        // Ein Kompressor mit Schluessel aus Spur 1: die Ueberblendung muss den Schluessel an
        // derselben Stelle lesen wie das Signal, auch wenn ein Block laenger ist als ihr Puffer.
        let input = scaled_sine(220.0, 0.3, 14_400);
        let key: Vec<f32> = (0..input.len())
            .map(|i| if (i / 2000) % 2 == 1 { 0.9 } else { 0.0 })
            .collect();
        let run = |block| {
            let mut chain = InsertChain::new(SR);
            chain.set_kind(0, Some(InsertKind::Compressor));
            for (param, value) in [(0, -30.0), (1, 20.0), (3, 0.5), (4, 30.0)] {
                assert!(chain.set_param(0, param, value));
            }
            assert!(chain.set_sidechain(0, Some(1)));
            run_switching(
                &mut chain,
                &input,
                &key,
                &[(1000, true), (3000, false), (5900, true), (6100, false)],
                block,
            )
        };
        let base = run(16);
        for block in [256usize, 4096] {
            let out = run(block);
            for (i, (a, b)) in out.iter().zip(&base).enumerate() {
                assert!(
                    (a - b).abs() < 1e-6,
                    "Block {block}, Frame {i}: {a} statt {b}"
                );
            }
        }
    }

    /// Werte vor dem ersten Block gelten sofort: eine frische Instanz klingt wie eine, deren Regler
    /// laengst angekommen sind. Sonst rutscht beim Einsetzen der Pegel.
    #[test]
    fn values_set_before_the_first_block_apply_at_once_in_every_kind() {
        const SR: f32 = 48_000.0;
        let tone = |i: usize| 0.25 * (std::f32::consts::TAU * 220.0 * i as f32 / SR).sin();
        let input: Vec<f32> = (0..2_400).map(tone).collect();
        let other: Vec<f32> = (0..2_400).map(|i| 0.7 * tone(3 * i)).collect();
        let play = |fx: &mut InsertFx| {
            let (mut l, mut r) = (input.clone(), other.clone());
            fx.process(&mut l, &mut r);
            l.append(&mut r);
            l
        };
        let built_in = [
            InsertKind::Eq,
            InsertKind::Delay,
            InsertKind::Reverb,
            InsertKind::Limiter,
            InsertKind::Compressor,
            InsertKind::Chorus,
            InsertKind::Flanger,
            InsertKind::Phaser,
            InsertKind::Saturation,
            InsertKind::Bitcrusher,
            InsertKind::Gate,
            InsertKind::DeEsser,
            InsertKind::Denoise,
        ];
        let rack = RackKind::ALL.iter().map(|&k| InsertKind::Rack(k));
        let mut found = Vec::new();
        for kind in built_in.into_iter().chain(rack) {
            for param in 0..kind.param_count() {
                let ends = match kind {
                    InsertKind::Rack(k) => {
                        let p = k.params()[usize::from(param)];
                        [p.min, p.max]
                    }
                    // Die Effekte begrenzen selbst.
                    _ => [-1e6, 1e6],
                };
                for value in ends {
                    let mut fresh = InsertFx::new(kind, SR);
                    fresh.set_param(param, value);
                    let mut settled = InsertFx::new(kind, SR);
                    settled.set_param(param, value);
                    for _ in 0..4 {
                        settled.process(&mut [0.0; 2_400], &mut [0.0; 2_400]);
                    }
                    settled.reset();
                    let (a, b) = (play(&mut fresh), play(&mut settled));
                    let off = a.iter().zip(&b).map(|(a, b)| (a - b).abs());
                    let off = off.fold(0.0, f32::max);
                    if off > 1e-3 {
                        found.push(format!("{kind:?} {param} auf {value}: {off}"));
                    }
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }
}
