//! Analyse Abgriff eines Insert Platzes (ADR 0049): Eingang und Ausgang eines Platzes fuer die
//! Spektrum Anzeige im Effektfenster, ausserhalb des Audio Threads gerechnet.
//!
//! Die Engine besitzt genau eine Sonde ([`Probe`]), im Konstruktor angelegt. Sie sitzt in der
//! Insert Kette, deren Platz ein Fenster angefordert hat, und schreibt dort je Stueck den Mittelwert
//! beider Kanaele vor und nach dem Platz als Paar (Eingang, Ausgang) in einen rtrb Ring fester
//! Groesse. Der Audio Thread allokiert nicht, sperrt nicht, gibt nichts aus und paniked nicht.
//!
//! * **Anforderung.** Die Oberflaeche setzt ueber [`AnalysisTap::set_request`] Ziel und Platz in
//!   ein Atomic. Die Engine liest es einmal je `render`. Steht dort nichts, sitzt die Sonde
//!   geparkt in der Engine und kostet nichts. Ein Wechsel des Ziels verschiebt nur den Zeiger
//!   (`Box<Probe>`) von Kette zu Kette, ohne Allokation.
//! * **Ueberlauf.** Ist der Ring zu voll, schreibt die Sonde so viele Frames, wie noch Platz
//!   haben, und zaehlt den Rest ([`AnalysisTap::dropped_frames`]). Der Audio Thread wartet nie.
//! * **Ohne Abnehmer.** Ist der [`AnalysisTap`] verworfen, schreibt die Sonde nichts mehr.
//!
//! Den Abnehmer holt man mit `Engine::take_analysis_tap`, bevor die Engine in den Audio Callback
//! wandert.

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use crate::insert::InsertTarget;

/// Frames (Paare aus Eingang und Ausgang), die der Ring fasst. Bei 48 kHz rund 0,68 s.
pub const ANALYSIS_FRAMES: usize = 1 << 15;
/// Groesste Stueckgroesse, die die Sonde ganz erfasst (`LIMITER_BLOCK` und `NOTE_BLOCK`). Ein
/// laengeres Stueck wird nur in diesem Anfang erfasst, es ist nur eine Anzeige.
pub(crate) const PROBE_BLOCK: usize = 256;

const KIND_SHIFT: u32 = 28;
const INDEX_MASK: u32 = 0x000F_FFFF;
const SLOT_MASK: u32 = 0xFF;

/// Kodiert Ziel und Platz in ein Wort, 0 heisst "nichts". `None` bei einem Index, der nicht passt.
fn encode(request: Option<(InsertTarget, usize)>) -> Option<u32> {
    let Some((target, slot)) = request else {
        return Some(0);
    };
    let slot = u32::try_from(slot).ok().filter(|s| *s <= SLOT_MASK)?;
    let (kind, index) = match target {
        InsertTarget::Master => (0, 0),
        InsertTarget::Plan(c) => (1, u32::try_from(c).ok()?),
        InsertTarget::Track(i) => (2, u32::try_from(i).ok()?),
    };
    (index <= INDEX_MASK).then_some(1 + ((kind << KIND_SHIFT) | (index << 8) | slot))
}

fn decode(word: u32) -> Option<(InsertTarget, usize)> {
    let word = word.checked_sub(1)?;
    let index = ((word >> 8) & INDEX_MASK) as usize;
    let slot = (word & SLOT_MASK) as usize;
    let target = match word >> KIND_SHIFT {
        0 => InsertTarget::Master,
        1 => InsertTarget::Plan(index),
        2 => InsertTarget::Track(index),
        _ => return None,
    };
    Some((target, slot))
}

/// Leseseite des Abgriffs, gehoert genau einem Thread (dem der Oberflaeche oder ihrer Bruecke).
#[derive(Debug)]
pub struct AnalysisTap {
    consumer: Consumer<f32>,
    dropped: Arc<AtomicU64>,
    request: Arc<AtomicU32>,
    sample_rate: f32,
}

impl AnalysisTap {
    /// Fordert den Platz `slot` des Ziels an, `None` schaltet den Abgriff aus. Ein Index, der
    /// nicht in das Wort passt, schaltet aus. Wirkt ab dem naechsten `render`.
    pub fn set_request(&self, request: Option<(InsertTarget, usize)>) {
        self.request
            .store(encode(request).unwrap_or(0), Ordering::Relaxed);
    }

    /// Die zuletzt gesetzte Anforderung.
    pub fn request(&self) -> Option<(InsertTarget, usize)> {
        decode(self.request.load(Ordering::Relaxed))
    }

    /// Kopiert so viele ganze Frames wie vorhanden und wie in `out` passen nach `out`
    /// (Eingang, Ausgang, Eingang, Ausgang ...) und liefert ihre Anzahl.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        let frames = (self.consumer.slots() / 2).min(out.len() / 2);
        let Some(dst) = out.get_mut(..2 * frames) else {
            return 0; // kann nicht vorkommen, frames passt in out
        };
        let (done, _) = self.consumer.pop_partial_slice(dst);
        done.len() / 2
    }

    /// Frames, die seit dem Anlegen wegen eines vollen Rings verworfen wurden.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Rate der Engine in Hz, mit der die Frames entstanden sind.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}

/// Die Schreibseite, sitzt in der Kette des angeforderten Platzes.
#[derive(Debug)]
pub(crate) struct Probe {
    /// Der Platz in der Kette, in der die Sonde sitzt.
    pub(crate) slot: usize,
    producer: Producer<f32>,
    dropped: Arc<AtomicU64>,
    /// Mittelwert der Kanaele vor dem Platz, solange das Stueck laeuft.
    pre: [f32; PROBE_BLOCK],
    pre_len: usize,
}

impl Probe {
    /// Merkt den Eingang des Platzes (Mittel aus links und rechts).
    pub(crate) fn capture_pre(&mut self, left: &[f32], right: &[f32]) {
        let n = left.len().min(right.len()).min(PROBE_BLOCK);
        for ((p, l), r) in self.pre.iter_mut().zip(left).zip(right).take(n) {
            *p = 0.5 * (l + r);
        }
        self.pre_len = n;
    }

    /// Schreibt den gemerkten Eingang zusammen mit dem Ausgang des Platzes in den Ring.
    pub(crate) fn write_post(&mut self, left: &[f32], right: &[f32]) {
        let n = self.pre_len.min(left.len()).min(right.len());
        self.pre_len = 0;
        if n == 0 || self.producer.is_abandoned() {
            return;
        }
        let fit = (self.producer.slots() / 2).min(n);
        let lost = n - fit;
        if lost > 0 {
            // `as` ist verlustfrei, `usize` hat hoechstens 64 Bit.
            self.dropped.fetch_add(lost as u64, Ordering::Relaxed);
        }
        if fit == 0 {
            return;
        }
        // Passt ganz hinein: der Leser kann `slots` inzwischen nur vergroessern.
        let Ok(mut chunk) = self.producer.write_chunk(2 * fit) else {
            return;
        };
        let (a, b) = chunk.as_mut_slices();
        let frames = self
            .pre
            .iter()
            .zip(left.iter().zip(right))
            .take(fit)
            .flat_map(|(pre, (l, r))| [*pre, 0.5 * (l + r)]);
        for (dst, v) in a.iter_mut().chain(b.iter_mut()).zip(frames) {
            *dst = v;
        }
        chunk.commit_all();
    }
}

/// Steuerung in der Engine: die Anforderung der Oberflaeche und wo die Sonde gerade sitzt.
#[derive(Debug)]
pub(crate) struct ProbeControl {
    request: Arc<AtomicU32>,
    /// Das zuletzt umgesetzte Wort.
    applied: u32,
    /// Die Sonde, solange sie in keiner Kette sitzt.
    parked: Option<Box<Probe>>,
}

impl ProbeControl {
    /// Die neue Anforderung, wenn sie sich seit dem letzten Aufruf geaendert hat: erst das alte
    /// Ziel, dann das neue. Ein Atomic Load, sonst nichts.
    pub(crate) fn changed(&mut self) -> Option<(Option<(InsertTarget, usize)>, u32)> {
        let want = self.request.load(Ordering::Relaxed);
        if want == self.applied {
            return None;
        }
        let old = decode(self.applied);
        self.applied = want;
        Some((old, want))
    }

    /// Das Ziel, das die Sonde bekommen soll, zur Anforderung `word`.
    pub(crate) fn target_of(word: u32) -> Option<(InsertTarget, usize)> {
        decode(word)
    }

    /// Nimmt die Sonde von der alten Kette zurueck.
    pub(crate) fn park(&mut self, probe: Option<Box<Probe>>) {
        if let Some(p) = probe {
            self.parked = Some(p);
        }
    }

    /// Gibt die geparkte Sonde fuer den Platz `slot` heraus.
    pub(crate) fn take(&mut self, slot: usize) -> Option<Box<Probe>> {
        let mut p = self.parked.take()?;
        p.slot = slot;
        Some(p)
    }
}

/// Legt Sonde, Steuerung und Abnehmer an, ausserhalb des Audio Threads.
pub(crate) fn probe_pair(sample_rate: f32, frames: usize) -> (ProbeControl, AnalysisTap) {
    let (producer, consumer) = RingBuffer::new(2 * frames.max(1));
    let dropped = Arc::new(AtomicU64::new(0));
    let request = Arc::new(AtomicU32::new(0));
    let probe = Box::new(Probe {
        slot: 0,
        producer,
        dropped: Arc::clone(&dropped),
        pre: [0.0; PROBE_BLOCK],
        pre_len: 0,
    });
    (
        ProbeControl {
            request: Arc::clone(&request),
            applied: 0,
            parked: Some(probe),
        },
        AnalysisTap {
            consumer,
            dropped,
            request,
            sample_rate,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip_and_zero_means_nothing() {
        for req in [
            None,
            Some((InsertTarget::Master, 0)),
            Some((InsertTarget::Master, 9)),
            Some((InsertTarget::Plan(63), 4)),
            Some((InsertTarget::Track(2), 7)),
        ] {
            let word = encode(req).unwrap();
            assert_eq!(decode(word), req);
            assert_eq!(word == 0, req.is_none());
        }
        assert_eq!(encode(Some((InsertTarget::Master, 1000))), None);
        assert_eq!(encode(Some((InsertTarget::Plan(usize::MAX), 0))), None);
        assert_eq!(decode(u32::MAX), None);
    }
}
