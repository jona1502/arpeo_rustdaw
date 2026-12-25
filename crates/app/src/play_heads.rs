//! Köpfe an der Spielposition (ADR 0031, Nachtrag): verschiebt der Nutzer während der Wiedergabe
//! einen gestreamten Clip, muss sein Strom erst an die neue Stelle springen. Bis dahin spielt die
//! Engine ein kurzes Stück der Datei aus dem Speicher, das der Plan mitbringt.
//!
//! Gelesen wird im Thread des Songs, nie im Audio Thread. Zahl, Länge und Zeit sind begrenzt: was
//! nicht mehr hineinpasst, schweigt wie bisher, bis der Strom bereit ist.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use rustdaw_engine::TempoTable;
use rustdaw_model::{AssetId, Tick};

/// So viele Millisekunden deckt ein Kopf ab: die Zeit bis zum Tausch und bis der Strom bereit ist.
pub const PLAY_HEAD_MS: u64 = 500;
/// So weit davor beginnt er, die gemeldete Position ist nur ungefähr.
const BEFORE_MS: u64 = 30;
/// Köpfe je Plan. Bei 48 kHz sind das höchstens rund 3 MB.
pub const MAX_PLAY_HEADS: usize = 16;
/// Ist so viel Zeit mit Lesen vergangen, gibt es keine weiteren Köpfe. Keine harte Grenze: ein
/// angefangener wird fertig gelesen.
const BUDGET: Duration = Duration::from_millis(40);
/// So lange nach einem Kopf braucht der Bereich in jedem neuen Plan wieder einen: der Strom wartet
/// an dessen Ende, und Köpfe wandern nicht mit. Länger als [`PLAY_HEAD_MS`].
const SETTLED: Duration = Duration::from_millis(700);
const _: () = assert!(SETTLED.as_millis() as u64 > PLAY_HEAD_MS + 100);
/// Eine ältere Position taugt nicht mehr (etwa wenn der Plan erst nach dem Laden entsteht).
const POSITION_AGE: Duration = Duration::from_millis(250);

/// Ein gestreamter Bereich, wie die Engine ihn wiedererkennt: Datei, Beginn und Offset in Samples.
type Placed = (AssetId, u64, u64);

/// Merkt sich über die Pläne hinweg, welche Ströme schon an ihrer Stelle laufen.
#[derive(Debug, Default)]
pub struct PlayHeads {
    /// Bereiche des letzten Plans und wann sie dorthin kamen oder zuletzt einen Kopf bekamen.
    placed: HashMap<Placed, Instant>,
}

impl PlayHeads {
    /// Beginnt einen Plan. `playing` ist die letzte bekannte Position und wann sie galt, `None`
    /// im Stillstand.
    pub fn begin(&mut self, playing: Option<(Tick, Instant)>, now: Instant) -> HeadPlan<'_> {
        HeadPlan {
            before: std::mem::take(&mut self.placed),
            placed: &mut self.placed,
            playing,
            now,
            left: MAX_PLAY_HEADS,
            spent: Duration::ZERO,
        }
    }

    /// Eine neue Engine hat noch keine Ströme.
    pub fn clear(&mut self) {
        self.placed.clear();
    }
}

/// Die Köpfe für einen Plan.
pub struct HeadPlan<'a> {
    before: HashMap<Placed, Instant>,
    placed: &'a mut HashMap<Placed, Instant>,
    playing: Option<(Tick, Instant)>,
    now: Instant,
    left: usize,
    spent: Duration,
}

impl HeadPlan<'_> {
    /// Welche Frames der Quelle der Bereich `(Beginn, Länge, Offset)` von `asset` im Speicher
    /// braucht, als `(Frame der Quelle, Länge)`. `None`, wenn sein Strom schon richtig läuft, er
    /// nicht gleich klingt oder die Grenzen erreicht sind.
    pub fn span(
        &mut self,
        tempo: &TempoTable,
        rate: u32,
        asset: AssetId,
        (start, len, offset): (u64, u64, u64),
    ) -> Option<(u64, usize)> {
        let key = (asset, start, offset);
        let since = self.before.get(&key).copied().unwrap_or(self.now);
        self.placed.insert(key, since);
        let (tick, at) = self.playing?;
        if self.now.saturating_duration_since(since) >= SETTLED
            || self.left == 0
            || at.elapsed() > POSITION_AGE
            || self.spent >= BUDGET
        {
            return None;
        }
        let frames = |ms: u64| u64::from(rate) * ms / 1000;
        let gone = (at.elapsed().as_secs_f64() * f64::from(rate)) as u64;
        let pos = tempo.tick_to_sample(tick.0).saturating_add(gone);
        let from = pos.saturating_sub(frames(BEFORE_MS)).max(start);
        let to = pos
            .saturating_add(frames(PLAY_HEAD_MS))
            .min(start.saturating_add(len));
        if from >= to {
            return None;
        }
        self.left -= 1;
        self.placed.insert(key, self.now);
        Some((offset + (from - start), (to - from) as usize))
    }

    /// Liest einen Kopf mit `read` und zählt die Zeit dafür.
    pub fn read<T>(&mut self, read: impl FnOnce() -> T) -> T {
        let begin = Instant::now();
        let out = read();
        self.spent += begin.elapsed();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;
    const LONG: u64 = 10 * RATE as u64;

    /// 120 BPM, die Position steht bei Sekunde 2 (Tick 3840).
    fn tempo() -> TempoTable {
        TempoTable::from_bpm(RATE, 960, &[(0, 120.0)])
    }

    fn spans(
        heads: &mut PlayHeads,
        now: Instant,
        regions: &[(u32, u64, u64)],
    ) -> Vec<Option<(u64, usize)>> {
        let mut plan = heads.begin(Some((Tick(3840), Instant::now())), now);
        let region = |&(id, start, offset): &(u32, u64, u64)| {
            plan.span(&tempo(), RATE, AssetId(id), (start, LONG, offset))
        };
        regions.iter().map(region).collect()
    }

    #[test]
    fn a_region_under_the_head_gets_the_material_there() {
        let mut heads = PlayHeads::default();
        let got = spans(&mut heads, Instant::now(), &[(1, 48_000, 100)]);
        let (from, n) = got[0].expect("Kopf");
        // Eine Sekunde im Bereich, 30 ms davor, dazu die paar Millisekunden des Tests.
        let begin = 100 + 48_000 - 1_440;
        assert!((begin..begin + 4_800).contains(&from), "{from}");
        assert_eq!(n, (RATE as usize) * 530 / 1000);
    }

    #[test]
    fn a_region_that_begins_soon_gets_its_start_and_a_later_one_nothing() {
        let mut heads = PlayHeads::default();
        let soon = 96_000 + 9_600;
        let got = spans(&mut heads, Instant::now(), &[(1, soon, 7), (2, 200_000, 0)]);
        assert_eq!(got[0].map(|(from, _)| from), Some(7));
        assert_eq!(got[1], None);
    }

    #[test]
    fn a_settled_region_needs_no_head_until_it_moves() {
        let mut heads = PlayHeads::default();
        let now = Instant::now();
        let at = |ms: u64| now + Duration::from_millis(ms);
        assert!(spans(&mut heads, now, &[(1, 0, 0)])[0].is_some());
        // Gleich danach kommt schon der nächste Plan: der Strom steht noch nicht sicher.
        assert!(spans(&mut heads, at(50), &[(1, 0, 0)])[0].is_some());
        // Er wartet noch am Ende des letzten Kopfes: ein Edit dazwischen braucht wieder einen.
        assert!(spans(&mut heads, at(300), &[(1, 0, 0)])[0].is_some());
        assert!(spans(&mut heads, at(750), &[(1, 0, 0)])[0].is_some());
        assert_eq!(spans(&mut heads, at(1_500), &[(1, 0, 0)]), [None]);
        assert!(spans(&mut heads, at(1_600), &[(1, 4_800, 0)])[0].is_some());
        // Zurück an die alte Stelle ist auch ein Sprung.
        assert!(spans(&mut heads, at(3_000), &[(1, 0, 0)])[0].is_some());
    }

    #[test]
    fn their_number_is_limited_and_nothing_is_read_while_stopped() {
        let mut heads = PlayHeads::default();
        let many: Vec<(u32, u64, u64)> = (0..100).map(|i| (i, 0, 0)).collect();
        let got = spans(&mut heads, Instant::now(), &many);
        assert_eq!(got.iter().flatten().count(), MAX_PLAY_HEADS);
        let mut plan = heads.begin(None, Instant::now());
        let region = (4_800, LONG, 0);
        assert_eq!(plan.span(&tempo(), RATE, AssetId(1), region), None);
    }
}
