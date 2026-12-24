//! Leitmelodie fuer Effekte (ADR 0075): Noten einer Spur, zeitrichtig am Platz eines Effekts.
//!
//! Der Plan traegt zu jeder MIDI Spur ihre Noten als [`Guide`], unabhaengig von Mute und
//! Instrument. [`SongClock`] merkt sich, wo der Song zuletzt spielte, und kennt den naechsten
//! Ruecksprung. Daraus baut [`GuideView`] je Effekt eine [`Cue`]: verschoben um alles, was das
//! Signal bis zu ihm schon verzoegert hat. Nichts davon allokiert im Audio Thread.

use rustdaw_dsp::rack::cue::Cue;
pub use rustdaw_dsp::rack::cue::{NoteStep, Span};

use crate::delay_comp::MAX_COMPENSATION_FRAMES;
use crate::plan::TempoTable;

/// Noten einer Spur fuer Effekte, die ihr folgen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Guide {
    /// Kennung der Spur, unabhaengig von ihrem Index im Plan.
    pub id: u32,
    /// Welche Noten ab welchem Sample klingen, nach `at` sortiert.
    pub steps: Vec<NoteStep>,
}

/// Hoechste Tonhoehe einer Note (MIDI).
const MAX_PITCH: u8 = 127;
/// Einsaetze bis zu diesem Abstand in Sekunden gelten als Akkord.
const CHORD_SECS: f64 = 0.03;
/// Klingt eine Note hoechstens so lange in die naechste hinein, ist es gebunden gespielt.
const LEGATO_SECS: f64 = 0.1;

impl Guide {
    /// Baut die Schritte aus Noten `(beginn, ende, tonhoehe)` in Samples. Gebunden gespielte
    /// Noten enden am Beginn der naechsten, sonst gaelte dort kurz ein Akkord.
    pub fn new(id: u32, sample_rate: u32, mut notes: Vec<(u64, u64, u8)>) -> Self {
        notes.retain(|&(from, to, pitch)| from < to && pitch <= MAX_PITCH);
        notes.sort_unstable();
        let samples = |secs: f64| (secs * f64::from(sample_rate)) as u64;
        let (chord, legato) = (samples(CHORD_SECS), samples(LEGATO_SECS));
        for i in 0..notes.len() {
            let (from, to, _) = notes[i];
            let next = notes[i + 1..].iter().find(|n| n.0 > from + chord);
            if let Some(next) = next
                && next.0 < to
                && to - next.0 <= legato
                && to < next.1
            {
                notes[i].1 = next.0;
            }
        }
        // Am selben Sample das Ende vor dem Beginn.
        let mut turns: Vec<(u64, bool, u8)> = (notes.iter())
            .flat_map(|&(from, to, pitch)| [(from, true, pitch), (to, false, pitch)])
            .collect();
        turns.sort_unstable();
        let mut held = [0u32; 128];
        let mut steps: Vec<NoteStep> = Vec::with_capacity(turns.len());
        let mut sounding = 0u128;
        for (at, on, pitch) in turns {
            let count = &mut held[usize::from(pitch)];
            *count = if on { *count + 1 } else { *count - 1 };
            let bit = 1u128 << pitch;
            sounding = if *count > 0 {
                sounding | bit
            } else {
                sounding & !bit
            };
            let step = NoteStep {
                at,
                notes: sounding,
            };
            match steps.last_mut() {
                Some(last) if last.at == at => *last = step,
                _ => steps.push(step),
            }
        }
        Self { id, steps }
    }
}

/// So weit zurueck wird der Song gebraucht: der laengste Weg vor einem Effekt und die Fenster
/// des Effekts selbst.
const PAST: i64 = 2 * MAX_COMPENSATION_FRAMES as i64 + 16_384;
/// So weit voraus steht der naechste Ruecksprung schon fest, rund 340 ms bei 48 kHz.
const FUTURE: i64 = 16_384;
/// Abschnitte zurueck und voraus.
const KEEP: usize = 56;
const AHEAD: usize = 8;

const STOPPED: Span = Span { at: 0, song: None };

/// Wo der Song in der letzten Zeit stand, auf einer Uhr, die immer weiterlaeuft.
pub(crate) struct SongClock {
    /// Frame, an dem das laufende Stueck beginnt.
    now: i64,
    spans: [Span; KEEP + AHEAD],
    len: usize,
    ahead: usize,
}

impl SongClock {
    pub(crate) fn new() -> Self {
        Self {
            now: 0,
            spans: [STOPPED; KEEP + AHEAD],
            len: 0,
            ahead: 0,
        }
    }

    /// Das Stueck ab jetzt spielt ab `song`, `None` steht. `turn` ist der naechste Sprung:
    /// Frames bis dahin, sein Ziel und die Frames zwischen zwei weiteren.
    pub(crate) fn play(&mut self, song: Option<u64>, turn: Option<(u64, u64, u64)>) {
        let last = self.len.checked_sub(1).and_then(|i| self.spans.get(i));
        let runs_on = last.is_some_and(|s| {
            let expected = s.song.map(|v| v.saturating_add(self.now.abs_diff(s.at)));
            expected == song
        });
        if !runs_on {
            if self.len == KEEP {
                self.spans.copy_within(1..KEEP, 0);
                self.len -= 1;
            }
            if let Some(slot) = self.spans.get_mut(self.len) {
                *slot = Span { at: self.now, song };
                self.len += 1;
            }
        }
        self.ahead = 0;
        let Some((first, target, length)) = turn else {
            return;
        };
        let mut away = first;
        while self.ahead < AHEAD && away <= FUTURE as u64 {
            if let Some(slot) = self.spans.get_mut(self.len + self.ahead) {
                *slot = Span {
                    at: self.now.saturating_add_unsigned(away),
                    song: Some(target),
                };
            }
            self.ahead += 1;
            away = away.saturating_add(length.max(1));
        }
    }

    /// Das Stueck ist fertig.
    pub(crate) fn advance(&mut self, frames: usize) {
        self.now = self.now.saturating_add_unsigned(frames as u64);
    }

    /// Rechnet die Vergangenheit auf ein neues Tempo um, der Tick bleibt gleich.
    pub(crate) fn retune(&mut self, old: &TempoTable, new: &TempoTable) {
        let from = self.now.saturating_sub(PAST);
        self.ahead = 0;
        for span in self.spans.iter_mut().take(self.len) {
            let Some(song) = &mut span.song else {
                continue;
            };
            // Nur das Ende zaehlt noch, von dort aus ist der Fehler klein.
            if span.at < from {
                *song = song.saturating_add(from.abs_diff(span.at));
                span.at = from;
            }
            *song = new.tick_to_sample(old.sample_to_tick(*song));
        }
    }

    fn spans(&self) -> &[Span] {
        self.spans.get(..self.len + self.ahead).unwrap_or_default()
    }
}

/// Die Leitmelodien aus Sicht eines Stuecks.
#[derive(Clone, Copy)]
pub(crate) struct GuideView<'a> {
    guides: &'a [Guide],
    spans: &'a [Span],
    /// Frame der Uhr, an dem das Stueck beginnt.
    now: i64,
}

impl<'a> GuideView<'a> {
    /// `guides` nach Kennung sortiert, das Stueck begann vor `ago` Frames.
    pub(crate) fn new(guides: &'a [Guide], clock: &'a SongClock, ago: usize) -> Self {
        Self {
            guides,
            spans: clock.spans(),
            now: clock.now.saturating_sub_unsigned(ago as u64),
        }
    }

    /// Dieselbe Sicht fuer ein Signal, das hier schon `frames` alt ist.
    pub(crate) fn late(self, frames: usize) -> Self {
        Self {
            now: self.now.saturating_sub_unsigned(frames as u64),
            ..self
        }
    }

    /// Melodie der Spur `source` ab Frame `at` des Stuecks, ohne Spur leer.
    pub(crate) fn cue(&self, source: u32, at: usize) -> Cue<'a> {
        let found = self.guides.binary_search_by_key(&source, |g| g.id);
        let guide = found.ok().and_then(|i| self.guides.get(i));
        let steps = guide.map_or(&[][..], |g| &g.steps);
        Cue::new(
            steps,
            self.spans,
            self.now.saturating_add_unsigned(at as u64),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(guide: &Guide) -> Vec<(u64, Vec<u8>)> {
        let pitches = |n: u128| (0..128u8).filter(|p| n >> p & 1 == 1).collect();
        guide
            .steps
            .iter()
            .map(|s| (s.at, pitches(s.notes)))
            .collect()
    }

    #[test]
    fn legato_overlaps_are_cut_and_chords_stay() {
        // Gebunden: 60 klingt 40 ms in 62 hinein. Danach ein Akkord mit 10 ms Versatz.
        let notes = vec![
            (0, 11_920, 60),
            (10_000, 20_000, 62),
            (30_000, 40_000, 60),
            (30_480, 40_500, 64),
        ];
        assert_eq!(
            list(&Guide::new(3, 48_000, notes)),
            vec![
                (0, vec![60]),
                (10_000, vec![62]),
                (20_000, vec![]),
                (30_000, vec![60]),
                (30_480, vec![60, 64]),
                (40_000, vec![64]),
                (40_500, vec![]),
            ]
        );
        // Ein Halteton unter der Melodie bleibt.
        let drone = vec![(0, 40_000, 48), (10_000, 20_000, 60)];
        assert_eq!(Guide::new(3, 48_000, drone).steps.len(), 4);
    }

    #[test]
    fn wild_notes_are_dropped() {
        let notes = vec![(5, 5, 60), (9, 2, 60), (0, 10, 128), (0, u64::MAX, 127)];
        assert_eq!(
            list(&Guide::new(0, 48_000, notes)),
            vec![(0, vec![127]), (u64::MAX, vec![])]
        );
        // Doppelte Noten derselben Hoehe enden mit der letzten.
        let twice = vec![(0, 100, 60), (50, 200, 60)];
        let steps = list(&Guide::new(0, 0, twice));
        assert_eq!(steps.last(), Some(&(200, vec![])));
    }

    #[test]
    fn the_clock_keeps_jumps_and_knows_the_next_one() {
        let guide = Guide::new(7, 48_000, vec![(0, 100, 60), (500, 1_000, 64)]);
        let guides = [guide];
        let mut clock = SongClock::new();
        clock.play(Some(400), Some((600, 0, 1_000)));
        let cue = GuideView::new(&guides, &clock, 0).cue(7, 0);
        assert_eq!(
            [99, 100, 599, 600].map(|t| cue.notes(t)),
            [0, 1 << 64, 1 << 64, 1 << 60]
        );
        clock.advance(600);
        clock.play(Some(0), None);
        clock.advance(50);
        clock.play(None, None);
        let view = GuideView::new(&guides, &clock, 0);
        let cue = view.late(50).cue(7, 0);
        assert_eq!(
            [-1, 0, 49, 50].map(|t| cue.notes(t)),
            [1 << 64, 1 << 60, 1 << 60, 0]
        );
        assert_eq!(view.cue(8, 0).notes(-40), 0, "unbekannte Spur");
    }

    #[test]
    fn many_jumps_keep_the_latest() {
        let mut clock = SongClock::new();
        for i in 0..500u64 {
            clock.play(Some(i * 1_000), Some((1, 0, 0)));
            clock.advance(3);
        }
        assert_eq!(clock.spans().len(), KEEP + AHEAD);
        let last = clock.spans()[KEEP - 1];
        assert_eq!((last.at, last.song), (1_497, Some(499_000)));
    }
}
