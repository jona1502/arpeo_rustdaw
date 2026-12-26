//! Leitmelodie fuer einen Effekt: welche Noten an welcher Stelle seines Eingangs dran sind.
//!
//! Die Noten stehen in Songzeit, der Effekt rechnet in Samples ab dem Anfang seines Blocks. Die
//! Abbildung dazwischen besteht aus Abschnitten (`Span`): Schleife, Sprung und Stop beginnen
//! einen neuen. Vergangene Abschnitte bleiben stehen, weil ein Effekt mit Latenz noch Material von
//! davor ausgibt, ein bekannter Ruecksprung steht schon vorher darin.
//!
//! Alles hier liest nur, ohne Allokation und ohne Panic.

/// Ab `at` (Samples im Song) klingen genau diese Noten, Bit 60 ist das mittlere C.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteStep {
    pub at: u64,
    pub notes: u128,
}

/// Ab `at` (Samples im Block, auch negativ) laeuft der Song ab `song`, `None` steht er.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub at: i64,
    pub song: Option<u64>,
}

/// So viele Schritte schaut eine Suche hoechstens an, mehr gibt keine Melodie her.
const LOOK: usize = 64;

/// Noten und Zeit fuer einen Aufruf. Beide Listen sind nach `at` sortiert.
#[derive(Clone, Copy, Debug)]
pub struct Cue<'a> {
    steps: &'a [NoteStep],
    spans: &'a [Span],
    /// Stelle im Block, die am ersten Sample des Aufrufs am Eingang liegt.
    start: i64,
}

impl<'a> Cue<'a> {
    #[must_use]
    pub fn new(steps: &'a [NoteStep], spans: &'a [Span], start: i64) -> Self {
        Self {
            steps,
            spans,
            start,
        }
    }

    /// Dieselbe Melodie fuer einen Aufruf, dessen erstes Sample `frames` spaeter liegt.
    #[must_use]
    pub fn later(self, frames: i64) -> Self {
        Self {
            start: self.start.saturating_add(frames),
            ..self
        }
    }

    /// Stelle im Block, Index des Abschnitts und Songstelle zu `t`, 0 ist das erste Sample.
    fn place(&self, t: i64) -> Option<(i64, usize, u64)> {
        let at = self.start.saturating_add(t);
        let index = self.spans.partition_point(|s| s.at <= at).checked_sub(1)?;
        let span = self.spans.get(index)?;
        let song = span.song?.saturating_add(at.abs_diff(span.at));
        Some((at, index, song))
    }

    /// Zahl der Schritte bis einschliesslich `song`.
    fn passed(&self, song: u64) -> usize {
        self.steps.partition_point(|s| s.at <= song)
    }

    fn sounding(&self, song: u64) -> u128 {
        let last = self.passed(song).checked_sub(1);
        last.and_then(|i| self.steps.get(i)).map_or(0, |s| s.notes)
    }

    /// Noten, die zur Zeit `t` dran sind, 0 ohne.
    #[must_use]
    pub fn notes(&self, t: i64) -> u128 {
        self.place(t).map_or(0, |(_, _, song)| self.sounding(song))
    }

    /// So lange gilt der Stand bei `t` schon, hoechstens seit Beginn des Abschnitts.
    #[must_use]
    pub fn lasted(&self, t: i64) -> i64 {
        let Some((at, index, song)) = self.place(t) else {
            return 0;
        };
        let run = self.spans.get(index).map_or(0, |s| at.saturating_sub(s.at));
        let last = self.passed(song).checked_sub(1);
        let step = last.and_then(|i| self.steps.get(i));
        step.map_or(run, |s| {
            run.min(i64::try_from(song.saturating_sub(s.at)).unwrap_or(i64::MAX))
        })
    }

    /// So lange gilt der Stand bei `t` noch, hoechstens `within` Samples.
    #[must_use]
    pub fn remains(&self, t: i64, within: i64) -> i64 {
        let Some((at, index, song)) = self.place(t) else {
            return 0;
        };
        let step = self.steps.get(self.passed(song));
        let step = step.and_then(|s| i64::try_from(s.at - song).ok());
        let span = self.spans.get(index + 1).map(|s| s.at.saturating_sub(at));
        within
            .min(step.unwrap_or(within))
            .min(span.unwrap_or(within))
    }

    /// Der naechste Einsatz in den `within` Samples nach `t`: Abstand und Noten dort. Ein Schritt,
    /// der nur Noten beendet, zaehlt nicht.
    #[must_use]
    pub fn next(&self, t: i64, within: i64) -> Option<(i64, u128)> {
        let at = self.start.saturating_add(t);
        let end = at.saturating_add(within);
        let mut current = self.notes(t);
        let first = self.spans.partition_point(|s| s.at <= at).saturating_sub(1);
        for (i, span) in self.spans.iter().enumerate().skip(first) {
            if span.at > end {
                break;
            }
            let Some(origin) = span.song else {
                current = 0;
                continue;
            };
            let from = span.at.max(at);
            let to = self
                .spans
                .get(i + 1)
                .map_or(end, |s| end.min(s.at.saturating_sub(1)));
            let song = origin.saturating_add(from.abs_diff(span.at));
            if from > at {
                let notes = self.sounding(song);
                if notes & !current != 0 {
                    return Some((from.saturating_sub(at), notes));
                }
                current = notes;
            }
            let steps = self.steps.get(self.passed(song)..).unwrap_or_default();
            for step in steps.iter().take(LOOK) {
                let ahead = i64::try_from(step.at - song).unwrap_or(i64::MAX);
                if ahead > to.saturating_sub(from) {
                    break;
                }
                if step.notes & !current != 0 {
                    return Some((from.saturating_sub(at).saturating_add(ahead), step.notes));
                }
                current = step.notes;
            }
        }
        None
    }

    /// Die letzte Note vor der Pause bei `t`, wenn sie hoechstens `within` Samples her ist:
    /// Abstand ihres Endes und Noten. Klingt bei `t` etwas, gibt es keine.
    #[must_use]
    pub fn last(&self, t: i64, within: i64) -> Option<(i64, u128)> {
        let at = self.start.saturating_add(t);
        let index = self.spans.partition_point(|s| s.at <= at).checked_sub(1)?;
        let span = self.spans.get(index)?;
        let run = at.saturating_sub(span.at);
        if let Some(origin) = span.song {
            let song = origin.saturating_add(at.abs_diff(span.at));
            let step = self.passed(song).checked_sub(1);
            if let Some((i, s)) = step.and_then(|i| Some((i, self.steps.get(i)?))) {
                if s.notes != 0 {
                    return None;
                }
                let gone = i64::try_from(song.saturating_sub(s.at)).unwrap_or(i64::MAX);
                // Im selben Abschnitt zu Ende gegangen.
                if gone < run {
                    let notes = i.checked_sub(1).and_then(|i| self.steps.get(i))?.notes;
                    return (notes != 0 && gone <= within).then_some((gone, notes));
                }
            }
        }
        // Der Sprung hat sie beendet.
        let before = self.spans.get(index.checked_sub(1)?)?;
        let song = before.song?.saturating_add(span.at.abs_diff(before.at));
        let notes = self.sounding(song.saturating_sub(1));
        (notes != 0 && run <= within).then_some((run, notes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const C: u128 = 1 << 60;
    const E: u128 = 1 << 64;

    fn steps(list: &[(u64, u128)]) -> Vec<NoteStep> {
        list.iter()
            .map(|&(at, notes)| NoteStep { at, notes })
            .collect()
    }

    fn spans(list: &[(i64, Option<u64>)]) -> Vec<Span> {
        list.iter().map(|&(at, song)| Span { at, song }).collect()
    }

    #[test]
    fn a_note_counts_from_its_first_to_before_its_last_sample() {
        let (steps, spans) = (steps(&[(1_000, C), (2_000, 0)]), spans(&[(0, Some(900))]));
        let cue = Cue::new(&steps, &spans, 0);
        assert_eq!([99, 100, 1_099, 1_100].map(|t| cue.notes(t)), [0, C, C, 0]);
        // Zweihundert Samples Latenz davor: derselbe Ton kommt spaeter an.
        let late = cue.later(-200);
        assert_eq!([299, 300].map(|t| late.notes(t)), [0, C]);
        // Vor dem ersten bekannten Abschnitt ist nichts dran.
        assert_eq!(late.notes(0), 0);
    }

    #[test]
    fn a_state_remains_until_the_next_step_or_jump() {
        let steps = steps(&[(0, C), (1_000, 0)]);
        let spans = spans(&[(0, Some(500)), (300, Some(0)), (2_000, None)]);
        let cue = Cue::new(&steps, &spans, 0);
        assert_eq!(cue.remains(100, 9_999), 200, "bis zum Sprung");
        assert_eq!(cue.remains(400, 9_999), 900);
        assert_eq!(cue.remains(400, 50), 50);
        assert_eq!(cue.remains(1_500, 9_999), 500);
        assert_eq!(cue.remains(2_500, 9_999), 0, "steht");
    }

    #[test]
    fn the_past_before_a_jump_stays_known() {
        let steps = steps(&[(0, C), (1_000, E), (2_000, 0)]);
        // Lief ab 500, sprang vor 100 Samples zurueck auf 0.
        let spans = spans(&[(-1_100, Some(500)), (-100, Some(0))]);
        let cue = Cue::new(&steps, &spans, 0);
        assert_eq!(
            [-601, -600, -101, -100, 0].map(|t| cue.notes(t)),
            [C, E, E, C, C]
        );
        assert_eq!(cue.lasted(0), 100);
        assert_eq!(cue.lasted(-600), 0);
    }

    #[test]
    fn the_next_note_is_found_across_the_end_of_a_loop() {
        let steps = steps(&[(0, C), (500, 0), (900, E), (1_000, 0)]);
        // Schleife von 0 bis 800, der Ruecksprung ist in 300 Samples.
        let spans = spans(&[(0, Some(500)), (300, Some(0))]);
        let cue = Cue::new(&steps, &spans, 0);
        assert_eq!(cue.next(0, 299), None);
        assert_eq!(cue.next(0, 300), Some((300, C)));
        assert_eq!(cue.next(200, 200), Some((100, C)));
        // Ohne Schleife kaeme das E.
        let open = [Span {
            at: 0,
            song: Some(500),
        }];
        assert_eq!(Cue::new(&steps, &open, 0).next(0, 400), Some((400, E)));
    }

    #[test]
    fn the_same_note_again_and_an_ending_one_are_no_new_note() {
        let steps = steps(&[(0, C | E), (100, C), (200, C | E), (300, 0), (350, C)]);
        let spans = spans(&[(0, Some(0))]);
        let cue = Cue::new(&steps, &spans, 0);
        assert_eq!(cue.next(0, 199), None);
        assert_eq!(cue.next(0, 200), Some((200, C | E)));
        assert_eq!(cue.next(210, 200), Some((140, C)), "nach einer Pause schon");
    }

    #[test]
    fn a_note_that_just_ended_is_found_even_behind_a_jump() {
        let steps = steps(&[(0, C), (1_000, 0)]);
        let play = spans(&[(0, Some(0))]);
        let cue = Cue::new(&steps, &play, 0);
        assert_eq!(cue.last(1_050, 100), Some((50, C)));
        assert_eq!(cue.last(1_050, 40), None);
        assert_eq!(cue.last(999, 100), None, "sie klingt noch");
        for after in [None, Some(5_000)] {
            let jump = spans(&[(0, Some(0)), (400, after)]);
            let cue = Cue::new(&steps, &jump, 0);
            assert_eq!(cue.last(430, 100), Some((30, C)), "{after:?}");
        }
    }

    #[test]
    fn nothing_known_is_no_note_and_no_panic() {
        let wild = spans(&[(i64::MIN, Some(u64::MAX)), (i64::MAX, None)]);
        let some = steps(&[(0, C), (u64::MAX, 0)]);
        for (steps, spans) in [(&some[..], &[][..]), (&[][..], &wild[..]), (&some, &wild)] {
            for start in [i64::MIN, 0, i64::MAX] {
                let cue = Cue::new(steps, spans, start);
                for t in [i64::MIN, -1, 0, i64::MAX] {
                    let _ = (cue.notes(t), cue.lasted(t));
                    let _ = (cue.next(t, i64::MAX), cue.last(t, i64::MAX));
                }
            }
        }
    }
}
