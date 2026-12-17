//! Spitzenwerte der laufenden Aufnahme für die Anzeige (ADR 0027, Nachtrag Live Clip).
//!
//! Der Schreiber Thread (nicht der Audio Thread) reduziert die aufgenommenen Frames auf
//! Minimum und Maximum je [`FRAMES_PER_PEAK`] Frames und legt sie in einen vorab angelegten
//! `rtrb` Ring. Die Oberfläche leert ihn bei jedem Takt. Ist sie zu langsam und der Ring voll,
//! fallen Spitzen weg und werden gezählt, nichts blockiert.
//!
//! Speicher: ein Paar sind 8 Byte, bei 48 kHz kommen 187,5 Paare je Sekunde, also etwa 1,5 kB je
//! Sekunde und 5,4 MB je Stunde Aufnahme auf der Seite der Oberfläche. Der Ring selbst fasst
//! [`RING_PEAKS`] Paare (rund 22 s bei 48 kHz) und bleibt fest.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rtrb::{Consumer, Producer, RingBuffer};

/// Frames je Spitzenpaar.
pub const FRAMES_PER_PEAK: usize = 256;

/// Größe des Rings in Paaren.
pub const RING_PEAKS: usize = 4096;

/// Minimum und Maximum über ein Fenster aus Frames (alle gewählten Kanäle zusammen).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Peak {
    /// Kleinster Wert.
    pub min: f32,
    /// Größter Wert.
    pub max: f32,
}

/// Reduziert interleaved Samples auf [`Peak`]s. Der Zustand geht über Blöcke und über
/// Kanal Grenzen hinweg, die Blockgröße spielt keine Rolle.
pub struct PeakReducer {
    channels: usize,
    per_peak: usize,
    sample_in_frame: usize,
    frames: usize,
    min: f32,
    max: f32,
}

impl PeakReducer {
    /// Ein Reduzierer für `channels` Kanäle und `frames_per_peak` Frames je Paar.
    pub fn new(channels: usize, frames_per_peak: usize) -> Self {
        Self {
            channels: channels.max(1),
            per_peak: frames_per_peak.max(1),
            sample_in_frame: 0,
            frames: 0,
            min: f32::INFINITY,
            max: f32::NEG_INFINITY,
        }
    }

    /// Verarbeitet einen Block interleaved Samples, jedes fertige Paar geht an `emit`.
    pub fn feed(&mut self, samples: &[f32], mut emit: impl FnMut(Peak)) {
        for &s in samples {
            // NaN würde Minimum und Maximum vergiften, es zählt als Stille.
            let s = if s.is_nan() { 0.0 } else { s };
            self.min = self.min.min(s);
            self.max = self.max.max(s);
            self.sample_in_frame += 1;
            if self.sample_in_frame < self.channels {
                continue;
            }
            self.sample_in_frame = 0;
            self.frames += 1;
            if self.frames == self.per_peak {
                emit(Peak {
                    min: self.min,
                    max: self.max,
                });
                self.frames = 0;
                self.min = f32::INFINITY;
                self.max = f32::NEG_INFINITY;
            }
        }
    }
}

/// Die Seite des Schreibers: legt Paare in den Ring und zählt, was nicht hineinpasst.
pub struct PeakTx {
    producer: Producer<Peak>,
    dropped: Arc<AtomicU64>,
}

/// Die Seite der Oberfläche.
pub struct PeakRx {
    consumer: Consumer<Peak>,
    dropped: Arc<AtomicU64>,
    seen_dropped: u64,
}

/// Ring für `capacity` Paare.
pub fn channel(capacity: usize) -> (PeakTx, PeakRx) {
    let (producer, consumer) = RingBuffer::<Peak>::new(capacity.max(1));
    let dropped = Arc::new(AtomicU64::new(0));
    (
        PeakTx {
            producer,
            dropped: Arc::clone(&dropped),
        },
        PeakRx {
            consumer,
            dropped,
            seen_dropped: 0,
        },
    )
}

impl PeakTx {
    /// Legt ein Paar ab, `false` (und gezählt), wenn der Ring voll ist. Blockiert nie.
    pub fn push(&mut self, peak: Peak) -> bool {
        if self.producer.push(peak).is_ok() {
            true
        } else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            false
        }
    }
}

impl PeakRx {
    /// Hängt alle bereitliegenden Paare an `out` und liefert, wie viele seit dem letzten Aufruf
    /// verloren gingen.
    pub fn drain_into(&mut self, out: &mut Vec<Peak>) -> u64 {
        while let Ok(p) = self.consumer.pop() {
            out.push(p);
        }
        let total = self.dropped.load(Ordering::Relaxed);
        let fresh = total - self.seen_dropped;
        self.seen_dropped = total;
        fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reduce(channels: usize, per: usize, data: &[f32]) -> Vec<Peak> {
        let mut r = PeakReducer::new(channels, per);
        let mut out = Vec::new();
        r.feed(data, |p| out.push(p));
        out
    }

    #[test]
    fn mono_frames_reduce_to_min_and_max_per_window() {
        let got = reduce(1, 4, &[0.1, -0.5, 0.3, 0.2, 1.0, 0.9, 0.8, 0.7, 0.5]);
        assert_eq!(
            got,
            [
                Peak {
                    min: -0.5,
                    max: 0.3
                },
                Peak { min: 0.7, max: 1.0 }
            ],
            "the ninth sample belongs to an unfinished window"
        );
    }

    #[test]
    fn all_channels_of_a_frame_count_together() {
        // Zwei Frames je Fenster, links 0.1/0.2, rechts -0.9/0.4.
        let got = reduce(2, 2, &[0.1, -0.9, 0.2, 0.4]);
        assert_eq!(
            got,
            [Peak {
                min: -0.9,
                max: 0.4
            }]
        );
    }

    #[test]
    fn block_boundaries_do_not_change_the_result() {
        let data: Vec<f32> = (0..2000)
            .map(|i| ((i * 37) % 101) as f32 / 50.0 - 1.0)
            .collect();
        let whole = reduce(2, 16, &data);
        let mut r = PeakReducer::new(2, 16);
        let mut split = Vec::new();
        // Ungerade Blockgrenzen schneiden auch mitten durch einen Frame.
        for block in data.chunks(7) {
            r.feed(block, |p| split.push(p));
        }
        assert_eq!(whole, split);
        assert_eq!(whole.len(), 1000 / 16);
    }

    #[test]
    fn a_window_of_silence_has_zero_range() {
        let got = reduce(1, 3, &[0.0; 3]);
        assert_eq!(got, [Peak { min: 0.0, max: 0.0 }]);
    }

    #[test]
    fn a_full_ring_drops_and_counts_without_blocking() {
        let (mut tx, mut rx) = channel(2);
        let p = Peak {
            min: -1.0,
            max: 1.0,
        };
        assert!(tx.push(p));
        assert!(tx.push(p));
        assert!(!tx.push(p), "the third pair does not fit");
        assert!(!tx.push(p));
        let mut out = Vec::new();
        assert_eq!(rx.drain_into(&mut out), 2, "two pairs were lost");
        assert_eq!(out.len(), 2);
        // Danach ist wieder Platz, und die Verluste zählen nicht doppelt.
        assert!(tx.push(p));
        assert_eq!(rx.drain_into(&mut out), 0);
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn a_slow_reader_never_stalls_the_producer() {
        let (mut tx, mut rx) = channel(8);
        let p = Peak { min: 0.0, max: 0.5 };
        let accepted = (0..10_000).filter(|_| tx.push(p)).count();
        assert_eq!(accepted, 8);
        let mut out = Vec::new();
        assert_eq!(rx.drain_into(&mut out), 10_000 - 8);
    }
}
