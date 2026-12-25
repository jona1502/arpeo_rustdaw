//! Wahl der Zielnote aus dem Verlauf der Tonhoehe.
//!
//! Eine andere Note muss um einen Abstand naeher liegen und eine Weile gelten, ehe sie die
//! laufende abloest. Die Weile haengt vom Ausschlag ab, den die Note bisher hatte: was nicht weiter
//! geht als das Vibrato, muss laenger bleiben. So springt ein weites Vibrato nicht zur Nachbarnote,
//! ein neuer Ton wird trotzdem schnell genommen.

/// Vorsprung in Halbtoenen, den eine andere Note braucht.
const MARGIN: f32 = 0.12;
/// So lange darf der Einsatz die Note noch frei suchen (Sekunden).
const SETTLE: f32 = 0.08;
/// Ab diesem Alter in Sekunden zaehlt der Ausschlag, davor schwingt die Stimme ein.
const STEADY: f32 = 0.1;
/// Der gemerkte Ausschlag klingt mit dieser Zeit in Sekunden ab.
const FADE: f32 = 1.5;
/// So viel weiter als der gewohnte Ausschlag gilt als neuer Ton.
const BEYOND: f32 = 1.2;
/// Naeher als so viele Halbtoene kann es auch der erste Ausschlag eines weiten Vibratos sein.
/// Vorher setzt noch kein Vibrato ein (Sekunden).
const CLOSE: f32 = 0.95;
const EARLY: f32 = 0.2;

/// Wer die Note langsam verlaesst, rutscht nur weg. Langsam heisst: naeher als die erste Zahl an
/// der Tonhoehe, die ueber `LAG` Sekunden geglaettet ist. Bis zu so vielen Halbtoenen Abstand gilt
/// die alte Note dann noch so viele Sekunden.
const LAG: f32 = 0.06;
const SLOW: (f32, f32, f32) = (0.3, 1.3, 0.6);

/// Kommt die vorige Note so bald zurueck, war der Wechsel nur ein Ausschlag (Sekunden).
const RETURN: f32 = 0.25;

/// Geduld der Wahl in Sekunden.
#[derive(Clone, Copy)]
pub struct Patience {
    /// Fuer einen Schritt, der ueber das Vibrato hinausgeht.
    pub step: f32,
    /// Fuer einen Ausschlag im gewohnten Rahmen.
    pub sway: f32,
    /// Spaetestens dann gilt die naechste Note, auch wenn die Stimme noch gleitet.
    pub most: f32,
}

/// Merkt sich die laufende Note.
#[derive(Clone, Copy, Default)]
pub struct Melody {
    note: Option<i32>,
    before: Option<i32>,
    /// Groesster Abstand zur vorigen Note, falls diese gleich wiederkommt.
    reach: f32,
    /// Zeit seit dem Einsatz der Stimme.
    since: f32,
    /// Alter der Note in Sekunden.
    age: f32,
    /// Kandidat und wie lange er schon gilt.
    next: Option<(i32, f32)>,
    /// Zeit seit dem Verlassen der Note.
    away: f32,
    /// Groesster Ausschlag in Halbtoenen, einmal innerhalb der Note und einmal im Ausflug.
    swing: f32,
    peak: f32,
    /// Geglaettete Tonhoehe und der groesste Abstand zu ihr im Ausflug.
    slow: f32,
    pace: f32,
    /// So lange liegt eine andere Note ohne Unterbrechung naeher, auch ohne Vorsprung.
    closer: f32,
}

impl Melody {
    pub fn note(&self) -> Option<i32> {
        self.note
    }

    pub fn age(&self) -> f32 {
        self.age
    }

    /// Ob gerade offen ist, ob ein neuer Ton beginnt.
    pub fn wavers(&self) -> bool {
        self.next.is_some()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Ersetzt die Note eines gerade begonnenen Tons, sein Alter laeuft weiter. `true`, wenn es
    /// eine andere ist.
    pub fn correct(&mut self, pitch: f32, notes: u16) -> bool {
        let best = Self::nearest(pitch, notes);
        if self.note.is_none() || best.is_none() || best == self.note {
            return false;
        }
        *self = Self {
            note: best,
            age: self.age,
            since: self.since,
            slow: pitch,
            ..Self::default()
        };
        true
    }

    /// Naechste erlaubte Note zu `pitch`, Bit 0 von `notes` ist C.
    fn nearest(pitch: f32, notes: u16) -> Option<i32> {
        let around = pitch.round() as i32;
        let away = |n: i32| (pitch - n as f32).abs();
        (around - 6..=around + 6)
            .filter(|&n| allowed(n, notes))
            .min_by(|&a, &b| away(a).total_cmp(&away(b)))
    }

    /// Neue Tonhoehe in Halbtoenen, `hop` Sekunden nach der vorigen. `true` bei neuer Note.
    pub fn follow(&mut self, pitch: f32, notes: u16, patience: Patience, hop: f32) -> bool {
        let Some(best) = Self::nearest(pitch, notes) else {
            self.clear();
            return false;
        };
        let Some(note) = self.note.filter(|&n| allowed(n, notes)) else {
            self.start(best);
            self.slow = pitch;
            return true;
        };
        self.age += hop;
        self.since += hop;
        self.slow += (pitch - self.slow) * (hop / LAG).min(1.0);
        self.closer = if best == note { 0.0 } else { self.closer + hop };
        self.pace = if best == note {
            0.0
        } else {
            self.pace.max((pitch - self.slow).abs())
        };
        let slides =
            self.since > EARLY && self.pace < SLOW.0 && (pitch - note as f32).abs() < SLOW.1;
        let patience = if slides {
            Patience {
                step: SLOW.2,
                sway: SLOW.2,
                most: SLOW.2,
            }
        } else {
            patience
        };
        if self.closer > 1.2 * patience.sway {
            self.start(best);
            return true;
        }
        self.swing -= self.swing * hop / FADE;
        let away = (pitch - note as f32).abs();
        if let Some(before) = self.before {
            self.reach = self.reach.max((pitch - before as f32).abs());
        }
        let settled = (self.since / SETTLE).min(1.0);
        if best == note || away < (pitch - best as f32).abs() + 2.0 * MARGIN * settled {
            // Zurueck vom Ausflug: so weit reicht das Vibrato.
            if self.age > STEADY {
                self.swing = self.swing.max(away).max(self.peak);
            }
            (self.next, self.away, self.peak) = (None, 0.0, 0.0);
            return false;
        }
        self.away += hop;
        self.peak = self.peak.max(away);
        let held = match self.next {
            Some((n, held)) if n == best => held + hop,
            _ => hop,
        };
        self.next = Some((best, held));
        let close = if self.age > EARLY { CLOSE } else { 0.0 };
        let wait = if self.since < SETTLE {
            2.0 * hop
        } else if away < close.max(BEYOND * self.swing) {
            patience.sway
        } else {
            patience.step
        };
        if held < wait && self.away < patience.most {
            return false;
        }
        self.start(best);
        true
    }

    /// Folgt einer vorgegebenen Note. `true` bei neuer Note.
    pub fn lead(&mut self, note: i32, hop: f32) -> bool {
        (self.next, self.away, self.closer) = (None, 0.0, 0.0);
        self.since += hop;
        if self.note == Some(note) {
            self.age += hop;
            return false;
        }
        self.start(note);
        true
    }

    fn start(&mut self, note: i32) {
        // Der Fehler lehrt, wie weit das Vibrato reicht, und passiert nicht noch einmal.
        let mistaken = self.before == Some(note) && self.age < RETURN;
        let swing = if mistaken {
            self.swing.max(self.reach)
        } else {
            self.swing
        };
        *self = Self {
            note: Some(note),
            before: self.note,
            since: self.since,
            swing,
            slow: self.slow,
            ..Self::default()
        };
    }
}

/// Ob die Note im Vorrat liegt.
pub fn allowed(note: i32, notes: u16) -> bool {
    notes >> note.rem_euclid(12) & 1 == 1
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: f32 = 0.002;
    const ALL: u16 = 0b1111_1111_1111;
    const PATIENCE: Patience = Patience {
        step: 0.03,
        sway: 0.1,
        most: 0.14,
    };

    /// Folgt einem Verlauf und liefert Zeit und Note jedes Wechsels.
    fn changes(secs: f32, notes: u16, pitch: impl Fn(f32) -> f32) -> Vec<(f32, i32)> {
        let mut melody = Melody::default();
        let mut out = Vec::new();
        for i in 0..(secs / HOP) as usize {
            let t = i as f32 * HOP;
            if melody.follow(pitch(t), notes, PATIENCE, HOP) {
                out.push((t, melody.note().unwrap_or(0)));
            }
        }
        out
    }

    #[test]
    fn vibrato_beyond_the_next_note_stays_on_its_own() {
        for depth in [0.3, 0.6, 0.8] {
            // Wie beim Singen setzt es erst nach dem Einsatz ein.
            let sway = |t: f32| (std::f32::consts::TAU * 5.5 * t).sin();
            let sung = |t: f32| 60.1 + depth * ((t - 0.15) / 0.2).clamp(0.0, 1.0) * sway(t);
            assert_eq!(changes(2.0, ALL, sung).len(), 1, "{depth}");
        }
    }

    #[test]
    fn a_new_tone_is_taken_quickly() {
        let all = changes(1.0, ALL, |t| if t < 0.5 { 60.0 } else { 62.0 });
        assert_eq!(all.len(), 2);
        assert!(all[1].1 == 62 && all[1].0 < 0.535, "{all:?}");
    }

    #[test]
    fn a_glide_does_not_stop_at_every_note() {
        let all = changes(1.0, ALL, |t| {
            60.0 + 7.0 * ((t - 0.4) / 0.06).clamp(0.0, 1.0)
        });
        assert!(
            all.len() <= 3 && all.last().is_some_and(|c| c.1 == 67),
            "{all:?}"
        );
    }

    #[test]
    fn a_tone_barely_nearer_to_another_note_wins_in_the_end() {
        let all = changes(1.0, ALL, |t| if t < 0.1 { 60.2 } else { 60.56 });
        assert!(
            all.last().is_some_and(|c| c.1 == 61 && c.0 < 0.3),
            "{all:?}"
        );
    }

    #[test]
    fn a_slowly_slipping_tone_keeps_its_note() {
        for way in [-0.9, 0.9] {
            let all = changes(1.0, ALL, |t| 60.0 + way * (t / 0.9).min(1.0));
            assert_eq!(all.len(), 1, "{all:?}");
        }
        // Wer dort bleibt, meint die andere Note.
        let all = changes(2.0, ALL, |t| 60.0 + (t / 0.9).min(1.0));
        assert_eq!(all.last().map(|c| c.1), Some(61));
    }

    #[test]
    fn only_allowed_notes_are_chosen() {
        let all = changes(0.2, 1 << 0 | 1 << 7, |_| 63.4);
        assert_eq!(all, [(0.0, 60)]);
        assert!(changes(0.2, 0, |_| 63.4).is_empty());
    }
}
