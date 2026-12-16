//! Abgriff des Master Ausgangs fuer Lautheitsmessung (LUFS, True Peak) ausserhalb des Audio
//! Threads.
//!
//! Die Engine schreibt am Ende jedes Stuecks genau die Frames, die sie ausgibt (nach Begrenzer
//! und letzter Absicherung, derselbe Punkt wie das Master Meter), in einen rtrb Ring fester
//! Groesse. Der Ring entsteht im Konstruktor der Engine und fasst [`TAP_FRAMES`] Stereo Frames
//! verschachtelt (links, rechts, links, rechts ...). Der Audio Thread allokiert nicht, sperrt
//! nicht, gibt nichts aus und paniked nicht.
//!
//! * **Ueberlauf.** Ist der Ring zu voll fuer ein Stueck, schreibt die Engine so viele ganze
//!   Frames, wie noch Platz haben, und zaehlt den Rest als verworfen
//!   ([`MasterTap::dropped_frames`]). Es gehen nur ganze Frames verloren, links und rechts
//!   bleiben gepaart.
//! * **Ohne Abnehmer.** Ist der [`MasterTap`] verworfen, schreibt die Engine nichts mehr und
//!   zaehlt auch nichts. Liegt er noch ungenommen in der Engine, laeuft der Ring einmal voll und
//!   danach wird nur gezaehlt.
//!
//! Den Abnehmer holt man mit `Engine::take_master_tap`, bevor die Engine in den Audio Callback
//! wandert, wie `meters` und `position`. Es gibt genau einen Abnehmer (SPSC).

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Stereo Frames, die der Ring fasst. Bei 48 kHz rund 1,4 s, bei 192 kHz rund 0,34 s, weit
/// mehr als zwischen zwei Leerungen des Messthreads anfallen.
pub const TAP_FRAMES: usize = 1 << 16;

/// Leseseite des Abgriffs, gehoert genau einem Thread (dem Messthread der app).
#[derive(Debug)]
pub struct MasterTap {
    consumer: Consumer<f32>,
    dropped: Arc<AtomicU64>,
    sample_rate: f32,
}

impl MasterTap {
    /// Kopiert so viele ganze Frames wie vorhanden und wie in `out` passen nach `out`
    /// (verschachtelt) und liefert ihre Anzahl. Ein ungerader Rest von `out` bleibt unberuehrt.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        let _ = (out, &mut self.consumer);
        0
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

/// Schreibseite, gehoert der Engine (Audio Thread).
#[derive(Debug)]
pub(crate) struct TapWriter {
    producer: Producer<f32>,
    dropped: Arc<AtomicU64>,
}

impl TapWriter {
    /// Schreibt die Frames eines Stuecks, ohne Allokation, Sperre oder Panic.
    pub(crate) fn write(&mut self, frames: &[[f32; 2]]) {
        let _ = (frames, &mut self.producer, &self.dropped);
    }
}

/// Legt den Ring an, ausserhalb des Audio Threads.
pub(crate) fn master_tap(sample_rate: f32, frames: usize) -> (TapWriter, MasterTap) {
    let (producer, consumer) = RingBuffer::new(2 * frames.max(1));
    let dropped = Arc::new(AtomicU64::new(0));
    (
        TapWriter {
            producer,
            dropped: Arc::clone(&dropped),
        },
        MasterTap {
            consumer,
            dropped,
            sample_rate,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(from: usize, n: usize) -> Vec<[f32; 2]> {
        (from..from + n).map(|i| [i as f32, -(i as f32)]).collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn frames_come_out_in_order_and_paired() {
        let (mut w, mut tap) = master_tap(48_000.0, 64);
        w.write(&frames(0, 10));
        w.write(&frames(10, 7));
        let mut out = vec![0.0; 2 * 64];
        assert_eq!(tap.read(&mut out), 17);
        let got: Vec<[f32; 2]> = out[..34].as_chunks::<2>().0.to_vec();
        assert_eq!(got, frames(0, 17));
        assert_eq!(tap.read(&mut out), 0);
        assert_eq!(tap.dropped_frames(), 0);
        assert_eq!(tap.sample_rate(), 48_000.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_full_ring_drops_whole_frames_and_counts_them() {
        let (mut w, mut tap) = master_tap(48_000.0, 16);
        w.write(&frames(0, 10));
        w.write(&frames(10, 10));
        assert_eq!(tap.dropped_frames(), 4);
        let mut out = vec![0.0; 2 * 32];
        assert_eq!(tap.read(&mut out), 16);
        assert_eq!(out[..32].as_chunks::<2>().0.to_vec(), frames(0, 16));
        // Nach dem Leeren ist wieder Platz.
        w.write(&frames(20, 3));
        assert_eq!(tap.read(&mut out), 3);
        assert_eq!(out[..6].as_chunks::<2>().0.to_vec(), frames(20, 3));
        assert_eq!(tap.dropped_frames(), 4);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reads_never_split_a_frame() {
        let (mut w, mut tap) = master_tap(48_000.0, 16);
        w.write(&frames(0, 5));
        // Ungerade Laenge: nur ganze Frames, der Rest bleibt unberuehrt.
        let mut out = vec![9.0; 5];
        assert_eq!(tap.read(&mut out), 2);
        assert_eq!(out, vec![0.0, 0.0, 1.0, -1.0, 9.0]);
        let mut out = vec![0.0; 2 * 16];
        assert_eq!(tap.read(&mut out), 3);
        assert_eq!(out[..6].as_chunks::<2>().0.to_vec(), frames(2, 3));
        assert_eq!(tap.read(&mut []), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn without_a_reader_nothing_is_written_or_counted() {
        let (mut w, tap) = master_tap(48_000.0, 4);
        let dropped = Arc::clone(&tap.dropped);
        drop(tap);
        w.write(&frames(0, 100));
        assert_eq!(dropped.load(Ordering::Relaxed), 0);
        w.write(&[]);
    }
}
