//! Latenzausgleich der Plan Spuren (ADR 0055): vorerst nur, wie die Latenz der Engine gelesen wird.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Groesste Verzoegerung je Leitung in Frames (rund 170 ms bei 48 kHz, acht
/// Rauschunterdrueckungen in Reihe). Ein groesserer Unterschied wird nur bis hierhin
/// ausgeglichen und gemeldet ([`LatencyReader::saturated`]).
pub const MAX_COMPENSATION_FRAMES: usize = 8192;

#[derive(Debug, Default)]
struct Cell {
    frames: AtomicU32,
    saturated: AtomicBool,
}

/// Lesezugriff auf die Latenz der Engine, fuer jeden Thread. Klonen kopiert nur den `Arc`.
#[derive(Debug, Clone, Default)]
pub struct LatencyReader {
    cell: Arc<Cell>,
}

impl LatencyReader {
    /// Latenz des Ausgangs in Frames, wie `Engine::latency_samples` nach dem letzten Block.
    pub fn frames(&self) -> u32 {
        self.cell.frames.load(Ordering::Relaxed)
    }

    /// Ob ein Weg mehr als [`MAX_COMPENSATION_FRAMES`] braeuchte und deshalb nicht ganz
    /// ausgeglichen ist.
    pub fn saturated(&self) -> bool {
        self.cell.saturated.load(Ordering::Relaxed)
    }

    pub(crate) fn publish(&self, frames: usize, saturated: bool) {
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        self.cell.frames.store(frames, Ordering::Relaxed);
        self.cell.saturated.store(saturated, Ordering::Relaxed);
    }
}
