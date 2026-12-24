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
//! Platz: der Ton in einem, Tonart und Noten im anderen. Beide tragen eine laufende Nummer je
//! Meldung. Der Leser nimmt sie nur zusammen, wenn die Nummern passen, und liest sonst neu. Hier
//! zaehlt der letzte Wert, und er gilt auch ohne Wiedergabe, damit das Mithoeren des Eingangs
//! etwas zeigt. In einer Pause fehlt nur der Ton, die Tonart bleibt.
//!
//! Dazu kommt je Platz die Verzoegerung, die sein Effekt gerade meldet, gebaut wie die Absenkung.
//! Auch sie gilt ohne Wiedergabe.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use rustdaw_dsp::rack::{PitchKey, PitchReading, PitchTone};

use crate::insert::{INSERT_SLOTS, InsertTarget};
use crate::plan_mix::PLAN_MIX_TRACKS;

/// Die Plaetze der Spuren, dahinter die der Plan Ketten, zuletzt die des Masters.
#[derive(Debug)]
struct Bank {
    slots: Box<[AtomicU64]>,
    /// Messwerte der Tonhoehen Korrektur je Platz, siehe [`pack_tone`] und [`pack_key`].
    pitch: Box<[[AtomicU64; 2]]>,
    /// Verzoegerung je Platz in Millisekunden, Eintraege wie in `slots`.
    delay: Box<[AtomicU64]>,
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

    /// Verzoegerung des Effekts im Platz in Millisekunden, wie er sie im letzten `render`
    /// gemeldet hat. `None` bei leerem Platz, schlafender Kette und unbekanntem Ziel.
    pub fn read_delay(&self, target: InsertTarget, slot: usize) -> Option<f32> {
        let bank = &self.bank;
        if slot >= INSERT_SLOTS {
            return None;
        }
        let entry = bank.delay.get(bank.base(target)? + slot)?;
        let block = bank.block.load(Ordering::Acquire);
        let (stamp, ms) = unpack(entry.load(Ordering::Relaxed));
        fresh(stamp, block).then_some(ms)
    }

    /// Was die Tonhoehen Korrektur im Platz im letzten `render` gehoert hat, Ton und Tonart aus
    /// derselben Meldung. `None` im Bypass, bei einem anderen Effekt und bei unbekanntem Ziel.
    pub fn read_pitch(&self, target: InsertTarget, slot: usize) -> Option<PitchReading> {
        let bank = &self.bank;
        if slot >= INSERT_SLOTS {
            return None;
        }
        let words = bank.pitch.get(bank.base(target)? + slot)?;
        let block = bank.block.load(Ordering::Acquire);
        let (tone, key) = (0..READ_TRIES).find_map(|_| read_pair(words))?;
        let [stamp_high, stamp_low, notes, detected] = halves(key);
        let stamp = u32::from(stamp_high) << 16 | u32::from(stamp_low);
        if !fresh(stamp, block) {
            return None;
        }
        let [_, pitch, target, cents] = halves(tone);
        let [tonic, certainty] = detected.to_be_bytes();
        Some(PitchReading {
            tone: (pitch != SILENT).then(|| PitchTone {
                pitch: f32::from(pitch) / SEMITONE,
                target: f32::from(target) / SEMITONE,
                cents: f32::from(cents.cast_signed()) / CENT,
            }),
            key: (tonic & KEY_BITS).checked_sub(1).map(|k| PitchKey {
                tonic: k % 12,
                minor: k >= 12,
            }),
            certainty: f32::from(certainty) / 255.0,
            notes: notes & 0xfff,
        })
    }
}

/// So oft liest die Oberflaeche ein Paar neu, wenn der Audio Thread gerade schreibt.
const READ_TRIES: usize = 64;

/// Beide Worte eines Platzes aus derselben Meldung, `None`, wenn gerade eine entsteht.
fn read_pair([tone, key]: &[AtomicU64; 2]) -> Option<(u64, u64)> {
    let first = key.load(Ordering::Acquire);
    let voice = tone.load(Ordering::Acquire);
    // Unveraenderte Tonart heisst: der Ton ist von derselben Meldung oder genau eine weiter, und
    // das zeigt seine Nummer.
    let same = key.load(Ordering::Relaxed) == first;
    (same && tone_number(voice) == key_number(first)).then_some((voice, first))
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
        entry.store(pack(stamp, db), Ordering::Relaxed);
    }

    /// Meldet nach einem Stueck die Verzoegerung des Effekts in Millisekunden. Ein Store.
    pub(crate) fn report_delay(&self, slot: usize, ms: f32) {
        let Some(entry) = self.bank.delay.get(self.base + slot) else {
            return; // wie in `report`
        };
        let stamp = self.bank.block.load(Ordering::Relaxed).wrapping_add(1);
        entry.store(pack(stamp, ms), Ordering::Relaxed);
    }

    /// Meldet nach einem Stueck, was die Tonhoehen Korrektur hoert. Zwei Stores.
    pub(crate) fn report_pitch(&self, slot: usize, reading: &PitchReading) {
        let Some([tone, key]) = self.bank.pitch.get(self.base + slot) else {
            return; // wie in `report`
        };
        let stamp = self.bank.block.load(Ordering::Relaxed).wrapping_add(1);
        let number = tone_number(tone.load(Ordering::Relaxed)).wrapping_add(1);
        tone.store(pack_tone(number, reading.tone), Ordering::Release);
        key.store(pack_key(stamp, number, reading), Ordering::Release);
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

/// Steht statt der Tonhoehe, wenn gerade kein Ton klingt.
const SILENT: u16 = u16::MAX;
/// Bits der Tonart in ihrem Byte, darueber drei Bits der Nummer.
const KEY_BITS: u8 = 0b1_1111;

/// Nummer der Meldung (7 Bit), gesungene Tonhoehe, Ziel und Korrektur. `as` saettigt bei `f32`.
fn pack_tone(number: u8, tone: Option<PitchTone>) -> u64 {
    let tone = tone.filter(|t| t.pitch.is_finite() && t.target.is_finite() && t.cents.is_finite());
    let semis = |v: f32| u64::from(((v * SEMITONE).round() as u16).min(SILENT - 1));
    let (pitch, target, cents) = tone.map_or((u64::from(SILENT), 0, 0), |t| {
        let cents = (t.cents * CENT).round() as i16;
        (semis(t.pitch), semis(t.target), cents.cast_unsigned())
    });
    u64::from(number & 0x7f) << 48 | pitch << 32 | target << 16 | u64::from(cents)
}

/// Nummer des `render` (32 Bit), Nummer der Meldung in den freien Bits (4 und 3), erlaubte Noten,
/// Tonart (0 keine, ab 1 Dur, ab 13 Moll) und Sicherheit.
fn pack_key(stamp: u32, number: u8, r: &PitchReading) -> u64 {
    let key = r
        .key
        .map_or(0, |k| 1 + k.tonic % 12 + if k.minor { 12 } else { 0 });
    let certainty = (r.certainty * 255.0).round() as u8;
    u64::from(stamp) << 32
        | u64::from(number & 0xf) << 28
        | u64::from(r.notes & 0xfff) << 16
        | u64::from(number >> 4 & 0b111) << 13
        | u64::from(key) << 8
        | u64::from(certainty)
}

/// Nummer der Meldung im Wort des Tons und im Wort der Tonart.
fn tone_number(word: u64) -> u8 {
    (word >> 48) as u8 & 0x7f
}

fn key_number(word: u64) -> u8 {
    (word >> 28) as u8 & 0xf | ((word >> 13) as u8 & 0b111) << 4
}

/// Die vier Teile eines Worts zu 16 Bit, der oberste zuerst.
fn halves(word: u64) -> [u16; 4] {
    [48, 32, 16, 0].map(|shift| (word >> shift) as u16)
}

fn pack(stamp: u32, value: f32) -> u64 {
    u64::from(stamp) << 32 | u64::from(value.to_bits())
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
            delay: (0..len).map(|_| AtomicU64::new(0)).collect(),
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
            tone: Some(PitchTone {
                pitch: 57.34,
                target: 57.0,
                cents: -31.5,
            }),
            key: Some(PitchKey {
                tonic: 9,
                minor: true,
            }),
            certainty: 0.8,
            notes: 0b1010_1011_0101,
        }
    }

    fn close(got: PitchReading, want: PitchReading) {
        assert_eq!(got.tone.is_some(), want.tone.is_some(), "{got:?}");
        if let (Some(got), Some(want)) = (got.tone, want.tone) {
            assert!((got.pitch - want.pitch).abs() < 0.005, "{got:?}");
            assert!((got.target - want.target).abs() < 0.005, "{got:?}");
            assert!((got.cents - want.cents).abs() < 0.06, "{got:?}");
        }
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
    fn the_delay_of_an_effect_arrives_without_playback_and_in_bypass() {
        let bank = reduction_bank(0);
        let mut chain = InsertChain::new(48_000.0);
        chain.report_reduction(bank.writer(PLAN));
        let limiter = InsertFx::new(InsertKind::Limiter, 48_000.0);
        let ms = limiter.latency_samples() as f32 / 48.0;
        assert!(ms > 0.0);
        chain.install(2, Box::new(limiter));
        chain.install(3, Box::new(InsertFx::new(InsertKind::Eq, 48_000.0)));
        assert_eq!(bank.read_delay(PLAN, 2), None, "vor dem ersten Block");
        block(&mut chain, &bank);
        let got = bank.read_delay(PLAN, 2).unwrap();
        assert!((got - ms).abs() < 1.0e-3, "{got} {ms}");
        assert_eq!(bank.read_delay(PLAN, 3), Some(0.0));
        assert_eq!(bank.read_delay(PLAN, 1), None, "leer");
        assert_eq!(bank.read_delay(PLAN, INSERT_SLOTS), None);
        chain.set_bypass(2, true);
        for _ in 0..200 {
            block(&mut chain, &bank);
        }
        // Im Bypass bleibt der Weg gleich lang.
        assert_eq!(bank.read_delay(PLAN, 2), Some(got));
        bank.finish_block(false);
        bank.finish_block(false);
        assert_eq!(bank.read_delay(PLAN, 2), None, "die Kette rechnet nicht");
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
            tone: Some(PitchTone {
                pitch: -3.0,
                target: 1.0e9,
                cents: -1.0e9,
            }),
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
        let tone = got.tone.unwrap();
        assert_eq!(tone.pitch, 0.0);
        assert!(tone.target < 256.0 && tone.cents >= -3_276.8);
        assert_eq!((got.certainty, got.notes), (0.0, 0xfff));
        assert!(got.key.unwrap().tonic < 12);
        let broken = PitchReading {
            tone: Some(PitchTone {
                pitch: f32::NAN,
                target: 57.0,
                cents: 0.0,
            }),
            ..reading()
        };
        writer.report_pitch(1, &broken);
        bank.finish_block(true);
        let got = bank.read_pitch(PLAN, 1).unwrap();
        assert_eq!((got.tone, got.key), (None, reading().key));
    }

    #[test]
    fn the_key_stays_in_a_pause_and_goes_when_the_effect_forgets_it() {
        let bank = reduction_bank(0);
        let pause = PitchReading {
            tone: None,
            ..reading()
        };
        let mut chain = chain(&bank, Fixed(Some(pause)));
        for _ in 0..200 {
            block(&mut chain, &bank);
            close(bank.read_pitch(PLAN, 2).unwrap(), pause);
        }
        let writer = bank.writer(PLAN).unwrap();
        let forgotten = PitchReading { key: None, ..pause };
        writer.report_pitch(2, &forgotten);
        bank.finish_block(false);
        close(bank.read_pitch(PLAN, 2).unwrap(), forgotten);
    }

    #[test]
    fn tone_and_key_always_come_from_the_same_report() {
        let bank = reduction_bank(0);
        let writer = bank.writer(PLAN).unwrap();
        // Ton und Noten tragen denselben Zaehler, gemischte Staende fallen damit auf.
        let report = |n: u16| PitchReading {
            tone: Some(PitchTone {
                pitch: f32::from(n % 128),
                target: 0.0,
                cents: 0.0,
            }),
            notes: n % 128,
            ..reading()
        };
        writer.report_pitch(0, &report(0));
        bank.finish_block(false);
        let reader = bank.clone();
        let reads = std::thread::spawn(move || {
            let mut seen = 0;
            for _ in 0..200_000 {
                if let Some(got) = reader.read_pitch(PLAN, 0) {
                    assert_eq!(got.tone.unwrap().pitch, f32::from(got.notes));
                    seen += 1;
                }
            }
            seen
        });
        let mut n = 0u16;
        while !reads.is_finished() {
            n = n.wrapping_add(1);
            writer.report_pitch(0, &report(n));
        }
        assert!(reads.join().unwrap() > 0);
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
