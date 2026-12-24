//! Verzoegerungsleitungen des Latenzausgleichs (ADR 0055).
//!
//! Eine [`Line`] ist ein Stereo Ring mit fester Laenge, in den die Quelle je Stueck schreibt. Ein
//! [`Tap`] liest daraus mit seiner eigenen Verzoegerung, mehrere Taps duerfen dieselbe Leitung
//! lesen. Alles wird beim Anlegen reserviert, Schreiben und Lesen allokieren nicht und panicken
//! nicht.
//!
//! Aendert sich die Verzoegerung eines Taps, blendet er ueber eine Rampe vom alten zum neuen
//! Abgriff, ohne Knack. Vorher wartet er so lange, wie der Aufrufer sagt (bis die Aenderung, die
//! ihn betrifft, an seiner Stelle ankommt, siehe `delay_comp`), und mindestens, bis die Leitung
//! die noetige Vorgeschichte hat.

/// Stereo Ring. `filled` zaehlt, wie viele der zuletzt geschriebenen Frames gueltig sind, alles
/// davor liest sich als Stille.
pub(crate) struct Line {
    left: Box<[f32]>,
    right: Box<[f32]>,
    /// Naechste Schreibstelle.
    write: usize,
    filled: usize,
    /// Frames Stille, die seit dem letzten Signal geschrieben wurden.
    quiet: usize,
}

impl Line {
    /// Leitung fuer Verzoegerungen bis `max_delay` bei Stuecken bis `max_block` Frames.
    pub(crate) fn new(max_delay: usize, max_block: usize) -> Self {
        let len = max_delay + max_block.max(1);
        // `vec!` mit Nullen holt Seiten ohne sie zu beschreiben: eine nie benutzte Leitung kostet
        // nur Adressraum.
        Self {
            left: vec![0.0; len].into_boxed_slice(),
            right: vec![0.0; len].into_boxed_slice(),
            write: 0,
            filled: 0,
            quiet: 0,
        }
    }

    /// Vergisst den Inhalt, ohne ihn zu ueberschreiben.
    pub(crate) fn clear(&mut self) {
        self.filled = 0;
        self.quiet = 0;
    }

    /// Gueltige Frames der Vorgeschichte.
    pub(crate) fn filled(&self) -> usize {
        self.filled
    }

    /// Haengt ein Stueck an.
    pub(crate) fn write(&mut self, left: &[f32], right: &[f32]) {
        self.quiet = 0;
        for (&l, &r) in left.iter().zip(right) {
            self.push(l, r);
        }
    }

    /// Haengt `n` Frames Stille an, solange ein Leser mit Verzoegerung `need` noch Signal sehen
    /// kann. Sonst wird die Leitung geleert und `false` geliefert: dann gibt es nichts zu lesen.
    pub(crate) fn drain(&mut self, n: usize, need: usize) -> bool {
        if self.filled == 0 || self.quiet >= need {
            self.clear();
            return false;
        }
        for _ in 0..n {
            self.push(0.0, 0.0);
        }
        self.quiet = self.quiet.saturating_add(n);
        true
    }

    fn push(&mut self, l: f32, r: f32) {
        if let (Some(dl), Some(dr)) = (
            self.left.get_mut(self.write),
            self.right.get_mut(self.write),
        ) {
            *dl = l;
            *dr = r;
        }
        self.write += 1;
        if self.write >= self.left.len() {
            self.write = 0;
        }
        self.filled = (self.filled + 1).min(self.left.len());
    }

    /// Der Frame, der `age` Frames vor dem zuletzt geschriebenen liegt.
    fn read(&self, age: usize) -> (f32, f32) {
        if age >= self.filled {
            return (0.0, 0.0);
        }
        let len = self.left.len();
        // `age < filled <= len`, die Stelle liegt also im Ring.
        let at = (self.write + len - 1 - age) % len;
        (
            self.left.get(at).copied().unwrap_or(0.0),
            self.right.get(at).copied().unwrap_or(0.0),
        )
    }
}

/// Formt den Anteil einer Ueberblendung so, dass sie weich beginnt und endet. Gerade Rampen haben
/// an beiden Enden einen Knick, den man bei einem gehaltenen Ton leise hoeren kann.
pub(crate) fn ease(g: f32) -> f32 {
    g * g * (3.0 - 2.0 * g)
}

/// Ein Abgriff mit eigener Verzoegerung.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tap {
    /// Verzoegerung, die gerade klingt.
    cur: usize,
    /// Ziel der laufenden Aenderung, sonst gleich `cur`.
    next: usize,
    /// Frames bis zum Beginn der Ueberblendung.
    hold: usize,
    /// Fortschritt der Ueberblendung in Frames.
    fade: u32,
}

impl Tap {
    /// Ob der Tap verzoegert oder gerade dabei ist, sich zu aendern.
    pub(crate) fn busy(&self) -> bool {
        self.cur != 0 || self.next != 0
    }

    /// Verzoegerung, die gerade klingt.
    pub(crate) fn current(&self) -> usize {
        self.cur
    }

    /// Verzoegerung, zu der der Tap unterwegs ist.
    pub(crate) fn target(&self) -> usize {
        self.next
    }

    /// Groesste Verzoegerung, die der Tap liest.
    pub(crate) fn reach(&self) -> usize {
        self.cur.max(self.next)
    }

    /// Springt auf `goal`, ohne Ueberblendung (noch nichts zu hoeren).
    pub(crate) fn snap(&mut self, goal: usize) {
        *self = Self {
            cur: goal,
            next: goal,
            hold: 0,
            fade: 0,
        };
    }

    /// Neues Ziel. Eine laufende Ueberblendung laeuft erst zu Ende, das neue Ziel gilt danach.
    /// `filled` ist die Vorgeschichte der Leitung, `wait` die Frames bis zum Umschalten.
    pub(crate) fn retarget(&mut self, goal: usize, filled: usize, wait: usize) {
        if self.fade > 0 || goal == self.next {
            return;
        }
        self.next = goal;
        self.hold = if goal > self.cur {
            wait.max(goal.saturating_sub(filled))
        } else {
            wait
        };
    }

    /// Liest die letzten `n` in `line` geschriebenen Frames verzoegert, `sink(k, l, r)` je Frame.
    /// `fade_len` ist die Laenge der Ueberblendung. Ohne Verzoegerung kommt genau das Geschriebene.
    pub(crate) fn read(
        &mut self,
        line: &Line,
        n: usize,
        fade_len: u32,
        mut sink: impl FnMut(usize, f32, f32),
    ) {
        for k in 0..n {
            // Alter des Frames `k` des Stuecks ohne Verzoegerung.
            let base = n - 1 - k;
            let (mut l, mut r) = line.read(base + self.cur);
            if self.next != self.cur {
                if self.hold > 0 {
                    self.hold -= 1;
                } else {
                    self.fade += 1;
                    let g = ease(self.fade as f32 / fade_len.max(1) as f32);
                    let (nl, nr) = line.read(base + self.next);
                    l += (nl - l) * g;
                    r += (nr - r) * g;
                    if self.fade >= fade_len.max(1) {
                        self.cur = self.next;
                        self.fade = 0;
                    }
                }
            }
            sink(k, l, r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Schiebt `input` in Stuecken durch Leitung und Tap.
    fn run(line: &mut Line, tap: &mut Tap, input: &[f32], block: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for b in input.chunks(block) {
            line.write(b, b);
            tap.read(line, b.len(), 4, |_, l, _| out.push(l));
        }
        out
    }

    fn ramp(n: usize) -> Vec<f32> {
        (1..=n).map(|i| i as f32).collect()
    }

    #[test]
    fn a_settled_tap_delays_by_exactly_its_frames_over_the_wrap() {
        for delay in [0usize, 1, 7, 16] {
            for block in [1usize, 3, 8] {
                let mut line = Line::new(16, 8);
                let mut tap = Tap::default();
                tap.snap(delay);
                let input = ramp(100);
                let out = run(&mut line, &mut tap, &input, block);
                for (i, &v) in out.iter().enumerate() {
                    let want = i.checked_sub(delay).map_or(0.0, |j| input[j]);
                    assert_eq!(v, want, "delay {delay} block {block} frame {i}");
                }
            }
        }
    }

    #[test]
    fn a_longer_delay_waits_for_history_and_then_fades_without_a_gap() {
        let mut line = Line::new(16, 8);
        let mut tap = Tap::default();
        let dc = [1.0f32; 64];
        run(&mut line, &mut tap, &dc[..8], 8);
        tap.retarget(10, 0, 0);
        let out = run(&mut line, &mut tap, &dc[..32], 8);
        // Gleichspannung: weder waehrend des Wartens noch beim Ueberblenden fehlt etwas.
        assert!(out.iter().all(|&v| v == 1.0), "{out:?}");
        assert_eq!((tap.cur, tap.next), (10, 10));
        tap.retarget(2, line.filled(), 0);
        let out = run(&mut line, &mut tap, &dc[..16], 8);
        assert!(out.iter().all(|&v| v == 1.0), "{out:?}");
        assert_eq!(tap.cur, 2);
    }

    #[test]
    fn a_drained_line_holds_the_tail_and_then_forgets() {
        let mut line = Line::new(16, 8);
        let mut tap = Tap::default();
        tap.snap(6);
        line.write(&[0.0, 0.0, 0.0, 5.0], &[0.0, 0.0, 0.0, 5.0]);
        tap.read(&line, 4, 4, |_, _, _| {});
        let mut tail = Vec::new();
        while line.drain(4, tap.reach()) {
            tap.read(&line, 4, 4, |_, l, _| tail.push(l));
        }
        assert_eq!(tail, [0.0, 0.0, 0.0, 0.0, 0.0, 5.0, 0.0, 0.0]);
        assert_eq!(line.filled(), 0);
        // Danach liest sich alles als Stille, auch was noch im Ring steht.
        line.write(&[1.0], &[1.0]);
        tap.read(&line, 1, 4, |_, l, _| assert_eq!(l, 0.0));
    }
}
