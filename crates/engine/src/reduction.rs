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

use rustdaw_dsp::rack::PitchReading;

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

    /// Was die Tonhoehen Korrektur im Platz im letzten `render` gehoert hat. `None` ohne Ton, im
    /// Bypass, bei einem anderen Effekt und bei unbekanntem Ziel.
    pub fn read_pitch(&self, target: InsertTarget, slot: usize) -> Option<PitchReading> {
        let _ = (target, slot);
        None
    }
}

/// Schreibseite einer Insert Kette, gehoert dem Audio Thread.
#[derive(Debug, Clone)]
pub(crate) struct ReductionWriter {
    bank: Arc<Bank>,
    base: usize,
}

impl ReductionWriter {
    /// Meldet die Absenkung nach einem Stueck. Nur ein Load und ein Store je Atomic.
    pub(crate) fn report(&self, slot: usize, db: f32) {
        let Some(entry) = self.bank.slots.get(self.base + slot) else {
            return; // kann nicht vorkommen, jede Kette hat INSERT_SLOTS Eintraege
        };
        let db = if db.is_finite() { db.max(0.0) } else { 0.0 };
        let stamp = self.bank.block.load(Ordering::Relaxed).wrapping_add(1);
        let (last, before) = unpack(entry.load(Ordering::Relaxed));
        let db = if last == stamp { db.max(before) } else { db };
        entry.store(
            (u64::from(stamp) << 32) | u64::from(db.to_bits()),
            Ordering::Relaxed,
        );
    }

    /// Meldet nach einem Stueck, was die Tonhoehen Korrektur hoert. Zwei Stores.
    pub(crate) fn report_pitch(&self, slot: usize, reading: &PitchReading) {
        let _ = (slot, reading);
    }
}

impl ReductionReader {
    /// Die Schreibseite der Kette `target`, `None` ohne solche Kette.
    pub(crate) fn writer(&self, target: InsertTarget) -> Option<ReductionWriter> {
        Some(ReductionWriter {
            bank: Arc::clone(&self.bank),
            base: self.bank.base(target)?,
        })
    }

    /// Schliesst ein `render` ab, im Audio Thread. Danach zaehlen aeltere Eintraege nicht mehr.
    pub(crate) fn finish_block(&self, playing: bool) {
        let block = self.bank.block.load(Ordering::Relaxed);
        self.bank.playing.store(playing, Ordering::Relaxed);
        self.bank
            .block
            .store(block.wrapping_add(1), Ordering::Release);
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_dsp::rack::PitchKey;
    use crate::insert::{InsertChain, InsertFx, InsertKind};
    use rustdaw_dsp::effect::Effect;
    use rustdaw_dsp::rack::{Param, RackEffect, RackKind};

    /// Misst nichts, sondern meldet, was der Test vorgibt.
    struct Fixed(Option<PitchReading>);

    impl Effect for Fixed {
        fn process(&mut self, _: &mut [f32], _: &mut [f32]) {}
        fn reset(&mut self) {}
        fn set_sample_rate(&mut self, _: f32) {}
    }

    impl RackEffect for Fixed {
        fn params(&self) -> &'static [Param] {
            &[]
        }
        fn set_param(&mut self, _: usize, _: f32) {}
        fn pitch_reading(&self) -> Option<PitchReading> {
            self.0
        }
    }

    const PLAN: InsertTarget = InsertTarget::Plan(3);

    fn reading() -> PitchReading {
        PitchReading {
            pitch: 57.34,
            target: 57.0,
            cents: -31.5,
            key: Some(PitchKey {
                tonic: 9,
                minor: true,
            }),
            certainty: 0.8,
            notes: 0b1010_1011_0101,
        }
    }

    fn close(got: PitchReading, want: PitchReading) {
        assert!((got.pitch - want.pitch).abs() < 0.005, "{got:?}");
        assert!((got.target - want.target).abs() < 0.005, "{got:?}");
        assert!((got.cents - want.cents).abs() < 0.06, "{got:?}");
        assert!((got.certainty - want.certainty).abs() < 0.005, "{got:?}");
        assert_eq!((got.key, got.notes), (want.key, want.notes));
    }

    fn chain(bank: &ReductionReader, fx: Fixed) -> InsertChain {
        let mut chain = InsertChain::new(48_000.0);
        chain.report_reduction(bank.writer(PLAN));
        let fx = InsertFx::Rack(
            RackKind::Tuner,
            Box::new(fx),
            crate::insert::DryDelay::new(0),
        );
        chain.install(2, Box::new(fx));
        chain
    }

    fn block(chain: &mut InsertChain, bank: &ReductionReader) {
        chain.process(&mut [0.1; 64], &mut [0.1; 64]);
        bank.finish_block(false);
    }

    #[test]
    fn a_reading_arrives_at_its_slot_even_without_playback() {
        let bank = reduction_bank(2);
        let mut chain = chain(&bank, Fixed(Some(reading())));
        assert_eq!(bank.read_pitch(PLAN, 2), None, "vor dem ersten Block");
        block(&mut chain, &bank);
        close(bank.read_pitch(PLAN, 2).unwrap(), reading());
        for (target, slot) in [
            (PLAN, 1),
            (PLAN, INSERT_SLOTS),
            (InsertTarget::Plan(2), 2),
            (InsertTarget::Plan(PLAN_MIX_TRACKS), 2),
            (InsertTarget::Track(9), 2),
            (InsertTarget::Master, 2),
        ] {
            assert_eq!(bank.read_pitch(target, slot), None, "{target:?} {slot}");
        }
        assert_eq!(bank.read(PLAN, 2), 0.0, "keine Absenkung");
    }

    #[test]
    fn a_reading_ends_with_the_voice_the_effect_and_in_bypass() {
        let bank = reduction_bank(0);
        let mut chain = chain(&bank, Fixed(Some(reading())));
        block(&mut chain, &bank);
        chain.set_bypass(2, true);
        block(&mut chain, &bank);
        assert_eq!(bank.read_pitch(PLAN, 2), None, "Bypass");
        chain.set_bypass(2, false);
        block(&mut chain, &bank);
        assert!(bank.read_pitch(PLAN, 2).is_some());
        let eq = InsertFx::new(InsertKind::Eq, 48_000.0);
        chain.install(2, Box::new(eq));
        block(&mut chain, &bank);
        assert_eq!(bank.read_pitch(PLAN, 2), None, "ersetzt");
    }

    #[test]
    fn extreme_and_broken_readings_stay_in_range() {
        let bank = reduction_bank(0);
        let writer = bank.writer(PLAN).unwrap();
        let wild = PitchReading {
            pitch: -3.0,
            target: 1.0e9,
            cents: -1.0e9,
            key: Some(PitchKey {
                tonic: 200,
                minor: false,
            }),
            certainty: f32::NAN,
            notes: u16::MAX,
        };
        writer.report_pitch(0, &wild);
        bank.finish_block(true);
        let got = bank.read_pitch(PLAN, 0).unwrap();
        assert_eq!(got.pitch, 0.0);
        assert!(got.target < 256.0 && got.cents >= -3_276.8);
        assert_eq!((got.certainty, got.notes), (0.0, 0xfff));
        assert!(got.key.unwrap().tonic < 12);
        let broken = PitchReading {
            pitch: f32::NAN,
            ..reading()
        };
        writer.report_pitch(1, &broken);
        bank.finish_block(true);
        assert_eq!(bank.read_pitch(PLAN, 1), None);
    }

    #[test]
    fn the_number_of_the_block_may_wrap() {
        let bank = reduction_bank(0);
        let writer = bank.writer(PLAN).unwrap();
        for start in [0xffff, 0x1_fffe, u32::MAX - 2] {
            bank.bank.block.store(start, Ordering::Relaxed);
            writer.report_pitch(0, &reading());
            bank.finish_block(true);
            assert!(bank.read_pitch(PLAN, 0).is_some(), "{start:x}");
            bank.finish_block(true);
            assert!(bank.read_pitch(PLAN, 0).is_none(), "{start:x}");
        }
    }
}
