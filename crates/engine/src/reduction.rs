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
//!
//! Dieselbe Bank traegt die Messwerte der Tonhoehen Korrektur (ADR 0070), zwei `AtomicU64` je
//! Platz: Tonhoehe, Ziel und Korrektur in einem, Tonart und Noten im anderen. Jedes Wort traegt
//! seine Nummer und ist fuer sich nie halb geschrieben. Hier zaehlt der letzte Wert, und er gilt
//! auch ohne Wiedergabe, damit das Mithoeren des Eingangs etwas zeigt.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use rustdaw_dsp::rack::{PitchKey, PitchReading};

use crate::insert::{INSERT_SLOTS, InsertTarget};
use crate::plan_mix::PLAN_MIX_TRACKS;

/// Die Plaetze der Spuren, dahinter die der Plan Ketten, zuletzt die des Masters.
#[derive(Debug)]
struct Bank {
    slots: Box<[AtomicU64]>,
    /// Messwerte der Tonhoehen Korrektur je Platz, siehe [`pack_voice`] und [`pack_key`].
    pitch: Box<[[AtomicU64; 2]]>,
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
        if fresh(stamp, block) { db } else { 0.0 }
    }

    /// Was die Tonhoehen Korrektur im Platz im letzten `render` gehoert hat. `None` ohne Ton, im
    /// Bypass, bei einem anderen Effekt und bei unbekanntem Ziel.
    pub fn read_pitch(&self, target: InsertTarget, slot: usize) -> Option<PitchReading> {
        let bank = &self.bank;
        if slot >= INSERT_SLOTS {
            return None;
        }
        let [voice, key] = bank.pitch.get(bank.base(target)? + slot)?;
        let block = bank.block.load(Ordering::Acquire);
        // Die Tonart wird zuletzt geschrieben: ist sie frisch, gehoert die Stimme dazu oder ist
        // schon neuer.
        let key = key.load(Ordering::Acquire);
        let voice = voice.load(Ordering::Relaxed);
        let [stamp_high, stamp_low, notes, detected] = halves(key);
        let stamp = u32::from(stamp_high) << 16 | u32::from(stamp_low);
        let [voice_stamp, pitch, target, cents] = halves(voice);
        // `as` schneidet auf die unteren 16 Bit, so steht die Nummer im ersten Wort.
        if !fresh(stamp, block) || voice_stamp.wrapping_sub(block as u16) > 2 {
            return None;
        }
        let [tonic, certainty] = detected.to_be_bytes();
        Some(PitchReading {
            pitch: f32::from(pitch) / SEMITONE,
            target: f32::from(target) / SEMITONE,
            cents: f32::from(cents.cast_signed()) / CENT,
            key: tonic.checked_sub(1).map(|k| PitchKey {
                tonic: k % 12,
                minor: k >= 12,
            }),
            certainty: f32::from(certainty) / 255.0,
            notes,
        })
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
        let Some([voice, key]) = self.bank.pitch.get(self.base + slot) else {
            return; // wie in `report`
        };
        if !(reading.pitch.is_finite() && reading.target.is_finite() && reading.cents.is_finite()) {
            return;
        }
        let stamp = self.bank.block.load(Ordering::Relaxed).wrapping_add(1);
        voice.store(pack_voice(stamp, reading), Ordering::Relaxed);
        key.store(pack_key(stamp, reading), Ordering::Release);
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

/// Ob ein Eintrag mit der Nummer `stamp` noch gilt, wenn `block` der letzte fertige `render` ist.
fn fresh(stamp: u32, block: u32) -> bool {
    stamp != 0 && stamp.wrapping_sub(block) <= 2
}

/// Schritte je Halbton im Wort der Stimme, 256 Halbtoene passen hinein.
const SEMITONE: f32 = 256.0;
/// Schritte je Cent der Korrektur, das reicht fuer mehr als zwei Oktaven.
const CENT: f32 = 10.0;

/// Nummer (untere 16 Bit), gesungene Tonhoehe, Ziel und Korrektur. `as` saettigt bei `f32`.
fn pack_voice(stamp: u32, r: &PitchReading) -> u64 {
    let semis = |v: f32| u64::from((v * SEMITONE).round() as u16);
    let cents = (r.cents * CENT).round() as i16;
    u64::from(stamp as u16) << 48
        | semis(r.pitch) << 32
        | semis(r.target) << 16
        | u64::from(cents.cast_unsigned())
}

/// Nummer (32 Bit), erlaubte Noten, Tonart (0 keine, ab 1 Dur, ab 13 Moll) und Sicherheit.
fn pack_key(stamp: u32, r: &PitchReading) -> u64 {
    let key = r
        .key
        .map_or(0, |k| 1 + k.tonic % 12 + if k.minor { 12 } else { 0 });
    let certainty = (r.certainty * 255.0).round() as u8;
    u64::from(stamp) << 32
        | u64::from(r.notes & 0xfff) << 16
        | u64::from(key) << 8
        | u64::from(certainty)
}

/// Die vier Teile eines Worts zu 16 Bit, der oberste zuerst.
fn halves(word: u64) -> [u16; 4] {
    [48, 32, 16, 0].map(|shift| (word >> shift) as u16)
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
            pitch: (0..len).map(|_| Default::default()).collect(),
            tracks,
            block: AtomicU32::new(0),
            playing: AtomicBool::new(false),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
