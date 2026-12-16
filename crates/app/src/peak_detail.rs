//! Feine Wellenform beim Dekodieren: sammelt Minimum und Maximum je Block von Frames und baut
//! daraus die `PeakPyramid` aus `rustdaw-analysis`, die als `PeakLevels` in die Oberfläche geht.
//!
//! Die Samples werden nicht gehalten, nur die Blöcke der feinsten Ebene. Das läuft im
//! Hintergrund Task des Imports, nie im Audio Thread.
//!
//! Speichergrenze: Ebene 0 hat höchstens [`MAX_BASE_BLOCKS`] Blöcke zu 8 Bytes (8 MiB), alle
//! Ebenen zusammen unter 16 MiB je Datei. Ist die Datei so lang, dass die Grenze erreicht
//! wird (bei 256 Frames je Block nach rund 2,7e8 Frames, etwa 100 Minuten bei 44,1 kHz),
//! werden je zwei benachbarte Blöcke zusammengefasst und die Blockgröße verdoppelt. Die Anzeige
//! wird dann nur beim stärksten Zoom etwas gröber, Minimum und Maximum gehen nie verloren.

use rustdaw_analysis::PeakPyramid;
use rustdaw_ui::song::peak_levels::PeakLevels;

/// Frames je Block der feinsten Ebene, solange die Datei kurz genug ist.
pub const BASE_FRAMES: usize = 256;

/// Obergrenze für die Blöcke der feinsten Ebene (gerade, damit sich Paare ergeben).
pub const MAX_BASE_BLOCKS: usize = 1 << 20;

/// Sammelt verschränkte Samples zu Blöcken aus Minimum und Maximum über alle Kanäle.
pub struct DetailBuilder {
    channels: usize,
    max_blocks: usize,
    /// Frames je fertigem Block, wächst durch Zusammenfassen.
    block_frames: usize,
    blocks: Vec<(f32, f32)>,
    lo: f32,
    hi: f32,
    in_frame: usize,
    in_block: usize,
    frames: u64,
}

impl DetailBuilder {
    /// Sammler für `channels` Kanäle mit den festen Grenzen [`BASE_FRAMES`] und
    /// [`MAX_BASE_BLOCKS`].
    pub fn new(channels: usize) -> Self {
        Self::with_limits(channels, BASE_FRAMES, MAX_BASE_BLOCKS)
    }

    /// Wie [`DetailBuilder::new`] mit eigenen Grenzen, für Tests. `max_blocks` wird auf eine
    /// gerade Zahl von mindestens 2 gebracht.
    pub fn with_limits(channels: usize, base_frames: usize, max_blocks: usize) -> Self {
        Self {
            channels: channels.max(1),
            max_blocks: (max_blocks.max(2) / 2) * 2,
            block_frames: base_frames.max(1),
            blocks: Vec::new(),
            lo: f32::INFINITY,
            hi: f32::NEG_INFINITY,
            in_frame: 0,
            in_block: 0,
            frames: 0,
        }
    }

    /// Nimmt verschränkte Samples auf. Nicht endliche Werte zählen als 0.
    pub fn push(&mut self, interleaved: &[f32]) {
        for &sample in interleaved {
            let value = if sample.is_finite() { sample } else { 0.0 };
            self.lo = self.lo.min(value);
            self.hi = self.hi.max(value);
            self.in_frame += 1;
            if self.in_frame < self.channels {
                continue;
            }
            self.in_frame = 0;
            self.frames += 1;
            self.in_block += 1;
            if self.in_block == self.block_frames {
                self.close_block();
                if self.blocks.len() >= self.max_blocks {
                    self.halve();
                }
            }
        }
    }

    /// Hängt den laufenden Block an und beginnt einen neuen.
    fn close_block(&mut self) {
        self.blocks.push((self.lo, self.hi));
        self.lo = f32::INFINITY;
        self.hi = f32::NEG_INFINITY;
        self.in_block = 0;
    }

    /// Fasst je zwei Blöcke zusammen und verdoppelt die Blockgröße. Der laufende Block ist
    /// kürzer als die alte Blockgröße und passt damit in die neue.
    fn halve(&mut self) {
        self.blocks = self
            .blocks
            .chunks(2)
            .map(|pair| {
                pair.iter()
                    .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &(a, b)| {
                        (lo.min(a), hi.max(b))
                    })
            })
            .collect();
        self.block_frames = self.block_frames.saturating_mul(2);
    }

    /// Frames, die bisher aufgenommen wurden.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Schließt den letzten Block ab und baut die Ebenen. `None` ohne Frames.
    pub fn finish(mut self) -> Option<PeakLevels> {
        if self.in_block > 0 {
            self.close_block();
        }
        if self.blocks.is_empty() {
            return None;
        }
        let pyramid = PeakPyramid::from_base(self.block_frames, self.blocks);
        let levels = (0..pyramid.level_count())
            .filter_map(|level| pyramid.level(level).map(<[(f32, f32)]>::to_vec))
            .collect();
        Some(PeakLevels::new(self.block_frames, self.frames, levels))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(levels: &PeakLevels) -> (f32, f32) {
        let last = levels.level(levels.level_count() - 1).unwrap();
        assert_eq!(last.len(), 1);
        last[0]
    }

    #[test]
    fn blocks_hold_the_true_min_and_max() {
        let mut b = DetailBuilder::with_limits(1, 4, 1024);
        b.push(&[
            0.1, -0.5, 0.3, 0.2, /* */ 0.9, 0.0, -0.2, 0.4, /* */ -0.7,
        ]);
        let levels = b.finish().unwrap();
        assert_eq!(levels.frames(), 9);
        assert_eq!(levels.bucket_size(0), 4);
        assert_eq!(
            levels.level(0).unwrap(),
            [(-0.5, 0.3), (-0.2, 0.9), (-0.7, -0.7)]
        );
        assert_eq!(top(&levels), (-0.7, 0.9));
    }

    #[test]
    fn all_channels_count_not_a_mix() {
        let mut b = DetailBuilder::with_limits(2, 2, 1024);
        // Links +0,5 / rechts -0,5 würde sich im Mittel auslöschen.
        b.push(&[0.5, -0.5, 0.25, -0.25, 0.1, 0.0]);
        let levels = b.finish().unwrap();
        assert_eq!(levels.level(0).unwrap(), [(-0.5, 0.5), (0.0, 0.1)]);
    }

    #[test]
    fn chunk_borders_do_not_matter() {
        let samples: Vec<f32> = (0..1000)
            .map(|i| ((i * 37 % 101) as f32 - 50.0) / 50.0)
            .collect();
        let mut whole = DetailBuilder::with_limits(2, 8, 1024);
        whole.push(&samples);
        let mut parts = DetailBuilder::with_limits(2, 8, 1024);
        // Auch Stücke mit ungerader Länge, die mitten in einem Frame enden.
        for chunk in samples.chunks(37) {
            parts.push(chunk);
        }
        assert_eq!(whole.finish(), parts.finish());
    }

    #[test]
    fn long_input_is_capped_without_losing_extremes() {
        let mut b = DetailBuilder::with_limits(1, 4, 8);
        let mut samples = vec![0.1f32; 1000];
        samples[10] = -0.9;
        samples[990] = 0.8;
        b.push(&samples);
        assert_eq!(b.frames(), 1000);
        let levels = b.finish().unwrap();
        let base = levels.level(0).unwrap();
        assert!(base.len() <= 8, "{} Blöcke", base.len());
        // Die Blockgröße ist gewachsen, deckt aber die ganze Datei.
        assert!(levels.bucket_size(0) >= 128);
        assert!(levels.bucket_size(0) * base.len() >= 1000);
        assert_eq!(top(&levels), (-0.9, 0.8));
        assert!(levels.byte_size() <= 2 * 8 * 8);
    }

    #[test]
    fn real_limits_bound_the_memory() {
        // Höchstens 8 MiB für die feinste Ebene, unter 16 MiB insgesamt.
        assert_eq!(MAX_BASE_BLOCKS * 8, 8 << 20);
        let mut b = DetailBuilder::new(1);
        b.push(&vec![0.5; BASE_FRAMES * 3 + 1]);
        let levels = b.finish().unwrap();
        assert_eq!(levels.level(0).unwrap().len(), 4);
        assert!(levels.byte_size() < 16 << 20);
    }

    #[test]
    fn non_finite_samples_count_as_silence() {
        let mut b = DetailBuilder::with_limits(1, 2, 16);
        b.push(&[f32::NAN, f32::INFINITY, 0.25, -0.25]);
        let levels = b.finish().unwrap();
        assert_eq!(levels.level(0).unwrap(), [(0.0, 0.0), (-0.25, 0.25)]);
    }

    #[test]
    fn no_frames_give_no_levels() {
        let b = DetailBuilder::with_limits(2, 4, 16);
        assert_eq!(b.frames(), 0);
        assert!(b.finish().is_none());
    }
}
