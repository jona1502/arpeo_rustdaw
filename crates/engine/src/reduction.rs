//! Absenkung der Dynamik Effekte je Insert Platz fuer die Oberflaeche, lock frei (ADR 0067).
//!
//! Die Bank entsteht einmal im Konstruktor der Engine: ein `AtomicU64` je Platz aller Insert
//! Ketten. Ein Eintrag haelt den Wert in dB und die Nummer des `render`, in dem er entstand. Der
//! Audio Thread schreibt nur, wenn ein Effekt mit Absenkung gerechnet hat, und raeumt nie auf: ein
//! Eintrag aus einem aelteren `render` zaehlt beim Lesen als 0. So zeigen Plaetze im Bypass,
//! entfernte Effekte und schlafende Ketten von selbst nichts mehr an. Ohne laufende Wiedergabe
//! liest jeder Platz 0.
//!
//! Innerhalb eines `render` zaehlt die groesste Absenkung aller Stuecke.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use crate::insert::{INSERT_SLOTS, InsertTarget};
use crate::plan_mix::PLAN_MIX_TRACKS;

/// Die Plaetze der Spuren, dahinter die der Plan Ketten, zuletzt die des Masters.
#[derive(Debug)]
struct Bank {
    slots: Box<[AtomicU64]>,
    /// Anzahl der Spuren des Testmusters.
    tracks: usize,
    /// Nummer des zuletzt fertigen `render`, 0 vor dem ersten.
    block: AtomicU32,
    playing: AtomicBool,
}

impl Bank {
    /// Erster Platz der Kette, `None` bei einer Kette, die es nicht gibt.
    fn base(&self, target: InsertTarget) -> Option<usize> {
        let chain = match target {
            InsertTarget::Track(i) => (i < self.tracks).then_some(i),
            InsertTarget::Plan(c) => (c < PLAN_MIX_TRACKS).then_some(self.tracks + c),
            InsertTarget::Master => Some(self.tracks + PLAN_MIX_TRACKS),
        };
        chain.map(|c| c * INSERT_SLOTS)
    }
}

/// Lesezugriff fuer jeden Thread. Klonen kopiert nur den `Arc`.
#[derive(Debug, Clone)]
pub struct ReductionReader {
    bank: Arc<Bank>,
}

impl ReductionReader {
    /// Absenkung des Platzes im letzten `render` in dB, nie negativ. 0 ohne Wiedergabe, bei
    /// einem leeren oder umgangenen Platz, einem Effekt ohne Absenkung und unbekanntem Ziel.
    pub fn read(&self, target: InsertTarget, slot: usize) -> f32 {
        let bank = &self.bank;
        if slot >= INSERT_SLOTS || !bank.playing.load(Ordering::Relaxed) {
            return 0.0;
        }
        let entry = bank.base(target).and_then(|b| bank.slots.get(b + slot));
        let Some(entry) = entry else {
            return 0.0;
        };
        // Erst die Nummer, dann der Eintrag: er stammt aus dem fertigen `render`, dem laufenden
        // oder, wenn der gerade zu Ende ging, schon aus dem naechsten.
        let block = bank.block.load(Ordering::Acquire);
        let (stamp, db) = unpack(entry.load(Ordering::Relaxed));
        if stamp != 0 && stamp.wrapping_sub(block) <= 2 {
            db
        } else {
            0.0
        }
    }
}

fn unpack(word: u64) -> (u32, f32) {
    // Die oberen 32 Bit sind die Nummer, die unteren der Wert, beide Schnitte sind gewollt.
    ((word >> 32) as u32, f32::from_bits(word as u32))
}

/// Legt die Bank an, ausserhalb des Audio Threads.
pub(crate) fn reduction_bank(tracks: usize) -> ReductionReader {
    let len = (tracks + PLAN_MIX_TRACKS + 1) * INSERT_SLOTS;
    ReductionReader {
        bank: Arc::new(Bank {
            slots: (0..len).map(|_| AtomicU64::new(0)).collect(),
            tracks,
            block: AtomicU32::new(0),
            playing: AtomicBool::new(false),
        }),
    }
}
