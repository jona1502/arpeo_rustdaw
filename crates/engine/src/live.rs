//! Live Noten: Noten von Tastaturklavier und MIDI Eingang in das Instrument einer Plan Spur
//! (ADR 0045).
//!
//! Die app (Oberflaeche oder ein MIDI Thread) schreibt ueber [`LiveNoteInput::push`] Ereignisse
//! in einen vorab angelegten `rtrb` Ring, die Engine (der Audio Thread) liest sie je Stueck zu
//! Beginn und reicht sie an die Stimmen der Ziel Spur. Das Ziel ist der Index der Plan Spur
//! (wie beim Monitoring, ADR 0027), die Engine kennt keine `TrackId`. Nichts davon sperrt,
//! allokiert, gibt etwas aus oder paniked, und das Protokoll bleibt unberuehrt.
//!
//! **Zeit.** Ein Ereignis hat keinen Zeitstempel: es wirkt am Anfang des naechsten Stuecks,
//! das die Engine liest (Versatz 0). Mehr als [`LIVE_BLOCK_EVENTS`] Ereignisse je Stueck
//! warten auf das naechste.
//!
//! **Ueberlauf.** Ist der Ring voll, verwirft der Sender das Ereignis und zaehlt es. Ein
//! verlorenes Aus faengt `LiveKind::AllOff` auf (beim Stoppen und beim Wechsel des Ziels).

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Ereignisse, die der Ring fasst.
pub const LIVE_RING_EVENTS: usize = 1024;

/// So viele Ereignisse liest die Engine hoechstens je Stueck.
pub const LIVE_BLOCK_EVENTS: usize = 256;

/// Art eines Live Ereignisses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveKind {
    /// Note beginnt.
    On,
    /// Note endet.
    Off,
    /// Alle Stimmen der Spur klingen aus (Tonhoehe und Anschlag zaehlen nicht).
    AllOff,
    /// Ein Regler der Tastatur (Tonhoehe und Anschlag zaehlen nicht). Nur fremde Instrumente
    /// kennen ihn, siehe [`crate::ExternalControl`].
    Control {
        /// MIDI Controller 0 bis 127, 128 Druck, 129 Pitch Rad.
        number: u8,
        /// 0 bis 127, beim Pitch Rad 0 bis 16383.
        value: u16,
    },
}

/// Ein Live Ereignis fuer die Plan Spur `track`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveNote {
    /// Index der Plan Spur (wie `Plan::tracks`).
    pub track: usize,
    /// Art.
    pub kind: LiveKind,
    /// MIDI Tonhoehe 0 bis 127.
    pub pitch: u8,
    /// Anschlag 1 bis 127, bei `Off` und `AllOff` ohne Bedeutung.
    pub velocity: u8,
}

impl LiveNote {
    /// Eine Note beginnt.
    pub fn on(track: usize, pitch: u8, velocity: u8) -> Self {
        Self {
            track,
            kind: LiveKind::On,
            pitch,
            velocity,
        }
    }

    /// Eine Note endet.
    pub fn off(track: usize, pitch: u8) -> Self {
        Self {
            track,
            kind: LiveKind::Off,
            pitch,
            velocity: 0,
        }
    }

    /// Alle Stimmen der Spur klingen aus.
    pub fn all_off(track: usize) -> Self {
        Self {
            track,
            kind: LiveKind::AllOff,
            pitch: 0,
            velocity: 0,
        }
    }

    /// Ein Regler steht auf `value`.
    pub fn control(track: usize, number: u8, value: u16) -> Self {
        Self {
            kind: LiveKind::Control { number, value },
            ..Self::all_off(track)
        }
    }
}

impl Default for LiveNote {
    fn default() -> Self {
        Self::all_off(0)
    }
}

#[derive(Debug, Default)]
struct Shared {
    overflow: AtomicU64,
}

/// Schreibseite, fuer die app (nicht der Audio Thread).
#[derive(Debug)]
pub struct LiveNoteInput {
    producer: Producer<LiveNote>,
    shared: Arc<Shared>,
}

/// Leseseite, gehoert der Engine (Audio Thread).
#[derive(Debug)]
pub(crate) struct LiveNoteReader {
    consumer: Consumer<LiveNote>,
}

/// Legt Ring und gemeinsamen Zustand an, ausserhalb des Audio Threads.
pub(crate) fn live_pair() -> (LiveNoteInput, LiveNoteReader) {
    let (producer, consumer) = RingBuffer::new(LIVE_RING_EVENTS);
    (
        LiveNoteInput {
            producer,
            shared: Arc::default(),
        },
        LiveNoteReader { consumer },
    )
}

impl LiveNoteInput {
    /// Legt ein Ereignis in den Ring. `false` (und gezaehlt), wenn der Ring voll ist.
    pub fn push(&mut self, note: LiveNote) -> bool {
        if self.producer.push(note).is_ok() {
            true
        } else {
            self.shared.overflow.fetch_add(1, Ordering::Relaxed);
            false
        }
    }

    /// Wie viele Ereignisse verloren gingen, weil der Ring voll war.
    pub fn overflow(&self) -> u64 {
        self.shared.overflow.load(Ordering::Relaxed)
    }
}

impl LiveNoteReader {
    /// Liest hoechstens `out.len()` Ereignisse, die aeltesten zuerst, und gibt ihre Zahl zurueck.
    pub(crate) fn drain(&mut self, out: &mut [LiveNote]) -> usize {
        let mut n = 0;
        for slot in out.iter_mut() {
            match self.consumer.pop() {
                Ok(note) => *slot = note,
                Err(_) => break,
            }
            n += 1;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_arrive_in_order_and_the_reader_stops_at_its_buffer() {
        let (mut input, mut reader) = live_pair();
        for p in 0..5 {
            assert!(input.push(LiveNote::on(1, 60 + p, 100)));
        }
        let mut buf = [LiveNote::default(); 3];
        assert_eq!(reader.drain(&mut buf), 3);
        assert_eq!(buf.map(|n| n.pitch), [60, 61, 62]);
        assert_eq!(reader.drain(&mut buf), 2);
        assert_eq!(buf[1], LiveNote::on(1, 64, 100));
        assert_eq!(reader.drain(&mut buf), 0);
    }

    #[test]
    fn a_full_ring_drops_and_counts() {
        let (mut input, mut reader) = live_pair();
        for _ in 0..LIVE_RING_EVENTS {
            assert!(input.push(LiveNote::off(0, 60)));
        }
        assert!(!input.push(LiveNote::off(0, 60)));
        assert_eq!(input.overflow(), 1);
        let mut buf = [LiveNote::default(); 8];
        assert_eq!(reader.drain(&mut buf), 8);
        assert!(input.push(LiveNote::all_off(2)));
    }
}
