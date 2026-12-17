//! Audio Logger: schneidet die letzten Minuten des Master Ausgangs mit (ADR 0030).
//!
//! Ein eigener Thread leert den zweiten Abgriff der Engine ([`MasterTap`], `take_capture_tap`)
//! in einen vorab angelegten Ringpuffer ([`History`]). "Sichern" schreibt dessen Inhalt in eine
//! WAV. Der Audio Thread kennt nur den Ring des Abgriffs, alles Weitere (Speicher, Datei) liegt
//! in diesem Thread.

/// Kürzester und längster Mitschnitt in Minuten.
pub const MIN_MINUTES: u32 = 1;
/// Längster Mitschnitt in Minuten (30 Minuten stereo bei 48 kHz sind rund 330 MB).
pub const MAX_MINUTES: u32 = 30;

/// Ringpuffer fester Größe für verschachtelte Stereo Frames, die letzten `capacity` Frames.
#[derive(Debug)]
#[allow(dead_code)] // Stub, folgt im naechsten Commit
pub struct History {
    buf: Vec<f32>,
    /// Nächste Schreibstelle in Samples.
    head: usize,
    /// Gültige Samples, höchstens `buf.len()`.
    filled: usize,
}

impl History {
    /// Ring für `frames` Stereo Frames, der Speicher wird hier angelegt.
    pub fn new(frames: usize) -> Self {
        let _ = frames;
        todo!("Ring")
    }

    /// Hängt verschachtelte Samples an. Was nicht mehr hineinpasst, verdrängt das Älteste.
    pub fn push(&mut self, data: &[f32]) {
        let _ = data;
        todo!("Ring")
    }

    /// Frames im Ring.
    pub fn frames(&self) -> usize {
        todo!("Ring")
    }

    /// Der Inhalt vom ältesten zum neuesten Sample, in zwei Stücken.
    pub fn slices(&self) -> (&[f32], &[f32]) {
        todo!("Ring")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(from: usize, frames: usize) -> Vec<f32> {
        (from * 2..(from + frames) * 2).map(|i| i as f32).collect()
    }

    fn all(h: &History) -> Vec<f32> {
        let (a, b) = h.slices();
        a.iter().chain(b).copied().collect()
    }

    #[test]
    fn an_empty_ring_has_no_frames() {
        let h = History::new(8);
        assert_eq!(h.frames(), 0);
        assert!(all(&h).is_empty());
    }

    #[test]
    fn it_keeps_everything_until_full_in_order() {
        let mut h = History::new(8);
        h.push(&ramp(0, 3));
        h.push(&ramp(3, 2));
        assert_eq!(h.frames(), 5);
        assert_eq!(all(&h), ramp(0, 5));
    }

    #[test]
    fn it_keeps_the_newest_frames_when_it_wraps() {
        let mut h = History::new(4);
        h.push(&ramp(0, 3));
        h.push(&ramp(3, 3));
        assert_eq!(h.frames(), 4);
        assert_eq!(all(&h), ramp(2, 4));
        h.push(&ramp(6, 1));
        assert_eq!(all(&h), ramp(3, 4));
    }

    #[test]
    fn a_block_larger_than_the_ring_keeps_its_tail() {
        let mut h = History::new(4);
        h.push(&ramp(0, 2));
        h.push(&ramp(2, 10));
        assert_eq!(h.frames(), 4);
        assert_eq!(all(&h), ramp(8, 4));
    }

    #[test]
    fn an_odd_trailing_sample_is_ignored() {
        let mut h = History::new(4);
        h.push(&[1.0, 2.0, 3.0]);
        assert_eq!(all(&h), vec![1.0, 2.0]);
    }
}
