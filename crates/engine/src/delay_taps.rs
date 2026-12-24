//! Leitungen der weiteren Ausgaenge fremder Instanzen im Latenzausgleich (`delay_comp`).
//!
//! Ein Abgriff verlaesst die Kette seiner Spur hinter seinem Platz, also ohne die Latenz der
//! Effekte danach, und trifft auf dem Ziel auf Wege, die spaeter ankommen koennen. Jeder bekommt
//! deshalb eine eigene Leitung. Sie gehoert zum Abgriff und nicht zu seiner Stelle im Plan, damit
//! ein neuer Plan die Signale nicht vertauscht.

use crate::delay_comp::MAX_COMPENSATION_FRAMES;
use crate::delay_line::{Line, Tap};
use crate::notes::NOTE_BLOCK;
use crate::plan::PLAN_MAX_CABLES;

/// Woran eine Leitung ihren Abgriff wiedererkennt: Platz der Leitungen der Quelle, Insert Platz,
/// Ausgang und Platz der Leitungen des Ziels.
pub(crate) type TapId = (usize, usize, usize, usize);

pub(crate) struct TapDelays {
    lines: Box<[Line]>,
    taps: Box<[Tap]>,
    ids: [Option<TapId>; PLAN_MAX_CABLES],
    goals: [usize; PLAN_MAX_CABLES],
    /// Leitung je Abgriff des Plans.
    line_of: [usize; PLAN_MAX_CABLES],
}

impl TapDelays {
    pub(crate) fn new() -> Self {
        Self {
            lines: (0..PLAN_MAX_CABLES)
                .map(|_| Line::new(MAX_COMPENSATION_FRAMES, NOTE_BLOCK))
                .collect(),
            taps: vec![Tap::default(); PLAN_MAX_CABLES].into_boxed_slice(),
            ids: [None; PLAN_MAX_CABLES],
            goals: [0; PLAN_MAX_CABLES],
            line_of: [0; PLAN_MAX_CABLES],
        }
    }

    /// Uebernimmt die Abgriffe eines Plans, `wanted(k)` nennt Kennung und Verzoegerung. Ein neuer
    /// beginnt leer und gleich an seinem Ziel.
    pub(crate) fn assign(
        &mut self,
        count: usize,
        wanted: impl Fn(usize) -> Option<(TapId, usize)>,
    ) {
        let count = count.min(PLAN_MAX_CABLES);
        let mut kept = [false; PLAN_MAX_CABLES];
        let mut placed = [false; PLAN_MAX_CABLES];
        for (k, (line, placed)) in self
            .line_of
            .iter_mut()
            .zip(&mut placed)
            .enumerate()
            .take(count)
        {
            let Some((id, _)) = wanted(k) else { continue };
            let found = self.ids.iter().position(|&x| x == Some(id));
            if let Some(at) = found
                && let Some(kept) = kept.get_mut(at)
                && !*kept
            {
                (*line, *kept, *placed) = (at, true, true);
            }
        }
        for (id, &kept) in self.ids.iter_mut().zip(&kept) {
            if !kept {
                *id = None;
            }
        }
        for (k, placed) in placed.iter().enumerate().take(count) {
            let Some((id, goal)) = wanted(k) else {
                continue;
            };
            if !placed && let Some(free) = self.ids.iter().position(Option::is_none) {
                if let (Some(line), Some(tap), Some(slot), Some(at)) = (
                    self.lines.get_mut(free),
                    self.taps.get_mut(free),
                    self.ids.get_mut(free),
                    self.line_of.get_mut(k),
                ) {
                    line.clear();
                    tap.snap(goal);
                    (*slot, *at) = (Some(id), free);
                }
            }
            if let Some(&at) = self.line_of.get(k)
                && let Some(kept) = self.goals.get_mut(at)
            {
                *kept = goal;
            }
        }
    }

    /// Stellt die Abgriffe auf ihre Ziele ein, `set` wie in `Compensation::begin`. Ob einer
    /// verzoegert.
    pub(crate) fn begin(&mut self, set: impl Fn(&mut Tap, usize, usize)) -> bool {
        let mut busy = false;
        let all = self.taps.iter_mut().zip(&self.lines).zip(&self.goals);
        for (((tap, line), &goal), _) in all.zip(&self.ids).filter(|(_, id)| id.is_some()) {
            set(tap, goal, line.filled());
            busy |= tap.busy();
        }
        busy
    }

    pub(crate) fn clear(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
    }

    /// Ob in der Leitung des Abgriffs `k` noch etwas steckt.
    pub(crate) fn holds(&self, k: usize) -> bool {
        let at = self.line_of.get(k).copied().unwrap_or(0);
        self.lines.get(at).is_some_and(|l| l.filled() > 0)
    }

    /// Schickt ein Stueck des Abgriffs `k` durch seine Leitung, ohne `signal` Stille. `false`, wenn
    /// nichts mehr kommt, sonst gehen die Frames an `sink`.
    pub(crate) fn run(
        &mut self,
        k: usize,
        signal: Option<(&[f32], &[f32])>,
        n: usize,
        fade_len: u32,
        sink: impl FnMut(usize, f32, f32),
    ) -> bool {
        let at = self.line_of.get(k).copied().unwrap_or(0);
        let (Some(line), Some(tap)) = (self.lines.get_mut(at), self.taps.get_mut(at)) else {
            return false; // kann nicht vorkommen
        };
        match signal {
            Some((left, right)) => line.write(left, right),
            None if !line.drain(n, tap.reach()) => return false,
            None => {}
        }
        tap.read(line, n, fade_len, sink);
        true
    }
}
