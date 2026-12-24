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
//! * **Stelle im Song.** Neben den Frames laeuft ein kleiner Ring mit [`SongMark`]: welches Frame
//!   an welchem Tick klingt, mit der Latenz des Wegs davor. Eine Marke entsteht nur, wenn sich das
//!   nicht aus der letzten ergibt (Start, Stop, Sprung, Schleife, Tempo).
//!
//! Den Abnehmer holt man mit `Engine::take_master_tap`, bevor die Engine in den Audio Callback
//! wandert, wie `meters` und `position`. Je Ring gibt es genau einen Abnehmer (SPSC). Die Engine hat zwei Ringe mit denselben
//! Frames: `take_master_tap` (Lautheit) und `take_capture_tap` (Mitschnitt, Audio Logger).

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Stereo Frames, die der Ring fasst. Bei 48 kHz rund 1,4 s, bei 192 kHz rund 0,34 s, weit
/// mehr als zwischen zwei Leerungen des Messthreads anfallen.
pub const TAP_FRAMES: usize = 1 << 16;

/// Marken, die der Ring neben den Frames fasst.
const MARKS: usize = 256;
/// So weit darf die Stelle neben der erwarteten liegen, bevor eine Marke noetig ist, in Ticks.
const MARK_TOLERANCE: f64 = 0.05;

/// Wo ein Frame des Abgriffs im Song klingt. Gilt bis zur naechsten Marke.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SongMark {
    /// Nummer des Frames wie [`MasterTap::next_frame`].
    pub frame: u64,
    /// Stelle im Song in Ticks.
    pub tick: f64,
    /// Ticks je Frame, 0 solange der Song steht (Stop, Vorzaehler, kein Plan).
    pub ticks_per_frame: f64,
}

impl SongMark {
    /// Stelle des Frames `frame` im Song, `None` solange er steht.
    pub fn tick_at(&self, frame: u64) -> Option<f64> {
        (self.ticks_per_frame > 0.0).then(|| self.reach(frame).max(0.0))
    }

    fn reach(&self, frame: u64) -> f64 {
        // Frames einer Aufnahme von Tagen passen genau in ein f64.
        self.tick + (frame as f64 - self.frame as f64) * self.ticks_per_frame
    }
}

/// Leseseite des Abgriffs, gehoert genau einem Thread (dem Messthread der app).
#[derive(Debug)]
pub struct MasterTap {
    consumer: Consumer<f32>,
    marks: Consumer<SongMark>,
    dropped: Arc<AtomicU64>,
    sample_rate: f32,
    /// Bisher gelesene Frames.
    read_frames: u64,
}

impl MasterTap {
    /// Kopiert so viele ganze Frames wie vorhanden und wie in `out` passen nach `out`
    /// (verschachtelt) und liefert ihre Anzahl. Ein ungerader Rest von `out` bleibt unberuehrt.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        // Der Schreiber legt nur ganze Frames ab, gelesen werden ebenso nur ganze.
        let frames = (self.consumer.slots() / 2).min(out.len() / 2);
        let Some(dst) = out.get_mut(..2 * frames) else {
            return 0; // kann nicht vorkommen, frames passt in out
        };
        let (done, _) = self.consumer.pop_partial_slice(dst);
        let got = done.len() / 2;
        self.read_frames += got as u64;
        got
    }

    /// Frames, die seit dem Anlegen wegen eines vollen Rings verworfen wurden.
    pub fn dropped_frames(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Nummer des Frames, das als naechstes gelesen wird, gezaehlt ab dem Anlegen der Engine
    /// samt den verworfenen. Gilt genau, nachdem [`Self::read`] den Ring geleert hat.
    pub fn next_frame(&self) -> u64 {
        self.read_frames + self.dropped_frames()
    }

    /// Holt die naechste Marke fuer ein Frame vor `before`. Erst die Frames lesen, dann ihre
    /// Marken: die Engine legt sie in der anderen Reihenfolge ab.
    pub fn take_mark(&mut self, before: u64) -> Option<SongMark> {
        let due = self.marks.peek().is_ok_and(|m| m.frame < before);
        due.then(|| self.marks.pop().ok()).flatten()
    }

    /// Ob es die Schreibseite nicht mehr gibt. Im Ring kann noch etwas liegen.
    pub fn is_abandoned(&self) -> bool {
        self.consumer.is_abandoned()
    }

    /// Rate der Engine in Hz, mit der die Frames entstanden sind.
    pub fn sample_rate(&self) -> f32 {
        self.sample_rate
    }
}

/// Eine Schreibseite eines Rings.
#[derive(Debug)]
pub(crate) struct Lane {
    producer: Producer<f32>,
    marks: Producer<SongMark>,
    /// Die zuletzt abgelegte Marke.
    last: SongMark,
    dropped: Arc<AtomicU64>,
    /// Alle angebotenen Frames, auch die verworfenen.
    offered: u64,
}

impl Lane {
    /// Das naechste Frame gehoert zu `tick`, klingt aber erst `late` Frames spaeter. Passt das
    /// zur letzten Marke, entsteht keine neue. Ist der Ring voll, holt der naechste Aufruf es nach.
    pub(crate) fn mark(&mut self, tick: f64, ticks_per_frame: f64, late: usize) {
        let mark = SongMark {
            frame: self.offered.saturating_add(late as u64),
            tick,
            ticks_per_frame,
        };
        let same = mark.ticks_per_frame == self.last.ticks_per_frame;
        let stands = mark.ticks_per_frame == 0.0;
        let due = (mark.tick - self.last.reach(mark.frame)).abs() > MARK_TOLERANCE;
        if (!same || !stands && due) && self.marks.push(mark).is_ok() {
            self.last = mark;
        }
    }

    /// Wie [`Self::write`] fuer getrennte Kanaele.
    pub(crate) fn write_pair(&mut self, left: &[f32], right: &[f32]) {
        for (left, right) in left.chunks(PAIRS).zip(right.chunks(PAIRS)) {
            let mut frames = [[0.0; 2]; PAIRS];
            for (frame, (&l, &r)) in frames.iter_mut().zip(left.iter().zip(right)) {
                *frame = [l, r];
            }
            let n = left.len().min(right.len());
            self.write(frames.get(..n).unwrap_or_default());
        }
    }

    fn write(&mut self, frames: &[[f32; 2]]) {
        if frames.is_empty() || self.producer.is_abandoned() {
            return;
        }
        self.offered = self.offered.saturating_add(frames.len() as u64);
        let fit = (self.producer.slots() / 2).min(frames.len());
        let lost = frames.len() - fit;
        if lost > 0 {
            // `as` ist verlustfrei, `usize` hat hoechstens 64 Bit.
            self.dropped.fetch_add(lost as u64, Ordering::Relaxed);
        }
        if let Some(keep) = frames.get(..fit) {
            // Passt ganz hinein: der Leser kann `slots` inzwischen nur vergroessern.
            let _ = self.producer.push_partial_slice(keep.as_flattened());
        }
    }
}

/// Frames, die [`Lane::write_pair`] auf einmal verschachtelt.
const PAIRS: usize = 64;

/// Legt einen Ring samt Marken an, ausserhalb des Audio Threads.
pub(crate) fn lane(sample_rate: f32, frames: usize) -> (Lane, MasterTap) {
    let (producer, consumer) = RingBuffer::new(2 * frames.max(1));
    let (marks, marks_out) = RingBuffer::new(MARKS);
    let dropped = Arc::new(AtomicU64::new(0));
    (
        Lane {
            producer,
            marks,
            last: SongMark::default(),
            dropped: Arc::clone(&dropped),
            offered: 0,
        },
        MasterTap {
            consumer,
            marks: marks_out,
            dropped,
            sample_rate,
            read_frames: 0,
        },
    )
}

/// Schreibseite, gehoert der Engine (Audio Thread). Schreibt in einen Ring oder in zwei
/// unabhaengige (Lautheit und Mitschnitt), jeder mit eigenem Ueberlauf.
#[derive(Debug)]
pub(crate) struct TapWriter {
    first: Lane,
    second: Option<Lane>,
}

impl TapWriter {
    /// Siehe [`Lane::mark`], nur fuer den ersten Ring: der Mitschnitt braucht keine Marken.
    pub(crate) fn mark(&mut self, tick: f64, ticks_per_frame: f64, late: usize) {
        self.first.mark(tick, ticks_per_frame, late);
    }

    /// Schreibt die Frames eines Stuecks, ohne Allokation, Sperre oder Panic.
    pub(crate) fn write(&mut self, frames: &[[f32; 2]]) {
        self.first.write(frames);
        if let Some(second) = &mut self.second {
            second.write(frames);
        }
    }
}

/// Legt einen Ring an, ausserhalb des Audio Threads (nur die Tests der Ringe brauchen ihn).
#[cfg(test)]
pub(crate) fn master_tap(sample_rate: f32, frames: usize) -> (TapWriter, MasterTap) {
    let (first, tap) = lane(sample_rate, frames);
    (
        TapWriter {
            first,
            second: None,
        },
        tap,
    )
}

/// Legt zwei unabhaengige Ringe fuer dieselben Frames an, ausserhalb des Audio Threads.
pub(crate) fn master_tap_pair(
    sample_rate: f32,
    frames: usize,
) -> (TapWriter, MasterTap, MasterTap) {
    let (first, a) = lane(sample_rate, frames);
    let (second, b) = lane(sample_rate, frames);
    (
        TapWriter {
            first,
            second: Some(second),
        },
        a,
        b,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(from: usize, n: usize) -> Vec<[f32; 2]> {
        (from..from + n).map(|i| [i as f32, -(i as f32)]).collect()
    }

    #[test]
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
    fn the_next_frame_counts_read_and_dropped_frames() {
        let (mut w, mut tap) = master_tap(48_000.0, 16);
        assert_eq!(tap.next_frame(), 0);
        let mut out = vec![0.0; 2 * 32];
        w.write(&frames(0, 10));
        assert_eq!(tap.read(&mut out), 10);
        assert_eq!(tap.next_frame(), 10);
        // 4 Frames passen nicht mehr: nach dem Leeren ist das naechste das 30. Frame.
        w.write(&frames(10, 20));
        assert_eq!(tap.read(&mut out), 16);
        assert_eq!(tap.next_frame(), 30);
    }

    #[test]
    fn marks_appear_only_where_the_song_does_not_run_on() {
        let (mut w, mut tap) = master_tap(48_000.0, 1_024);
        let mut out = vec![0.0; 2 * 1_024];
        // Steht, laeuft 30 Frames durch, springt, haelt an.
        for (tick, per) in [
            (0.0, 0.0),
            (100.0, 0.5),
            (105.0, 0.5),
            (110.0, 0.5),
            (7.0, 0.5),
            (12.0, 0.0),
        ] {
            w.mark(tick, per, 3);
            w.write(&frames(0, 10));
        }
        assert_eq!(tap.read(&mut out), 60);
        let mark = |frame, tick, ticks_per_frame| SongMark {
            frame,
            tick,
            ticks_per_frame,
        };
        assert_eq!(tap.take_mark(13), None, "gilt erst ab Frame 13");
        assert_eq!(tap.take_mark(14), Some(mark(13, 100.0, 0.5)));
        assert_eq!(tap.take_mark(60), Some(mark(43, 7.0, 0.5)));
        let last = tap.take_mark(60).unwrap();
        assert_eq!(last, mark(53, 12.0, 0.0));
        assert_eq!(tap.take_mark(u64::MAX), None);
        assert_eq!(mark(13, 100.0, 0.5).tick_at(33), Some(110.0));
        assert_eq!(last.tick_at(80), None);
    }

    #[test]
    fn a_lost_mark_is_made_up_for() {
        let (mut w, mut tap) = master_tap(48_000.0, 4_096);
        for i in 0..MARKS + 5 {
            w.mark(1_000.0 * i as f64, 1.0, 0);
            w.write(&frames(0, 1));
        }
        while tap.take_mark(u64::MAX).is_some() {}
        w.mark(9.0, 1.0, 0);
        assert_eq!(tap.take_mark(u64::MAX).map(|m| m.tick), Some(9.0));
    }

    #[test]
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
    fn without_a_reader_nothing_is_written_or_counted() {
        let (mut w, tap) = master_tap(48_000.0, 4);
        let dropped = Arc::clone(&tap.dropped);
        drop(tap);
        w.write(&frames(0, 100));
        assert_eq!(dropped.load(Ordering::Relaxed), 0);
        w.write(&[]);
    }

    #[test]
    fn both_readers_get_every_frame_and_count_their_own_drops() {
        let (mut w, mut a, mut b) = master_tap_pair(48_000.0, 16);
        w.write(&frames(0, 10));
        let mut out = vec![0.0; 2 * 32];
        // Nur `a` leert: `b` laeuft beim naechsten Stueck voll und zaehlt allein.
        assert_eq!(a.read(&mut out), 10);
        w.write(&frames(10, 10));
        assert_eq!(a.dropped_frames(), 0);
        assert_eq!(b.dropped_frames(), 4);
        assert_eq!(a.read(&mut out), 10);
        assert_eq!(out[..20].as_chunks::<2>().0.to_vec(), frames(10, 10));
        assert_eq!(b.read(&mut out), 16);
        assert_eq!(out[..32].as_chunks::<2>().0.to_vec(), frames(0, 16));
    }

    #[test]
    fn a_dropped_reader_leaves_the_other_one_running() {
        let (mut w, a, mut b) = master_tap_pair(48_000.0, 16);
        drop(a);
        w.write(&frames(0, 5));
        let mut out = vec![0.0; 2 * 8];
        assert_eq!(b.read(&mut out), 5);
        drop(b);
        w.write(&frames(0, 100));
    }
}
