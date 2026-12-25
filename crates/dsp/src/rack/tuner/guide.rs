//! Zielnote aus einer Leitmelodie ("Ziel" auf Melodie).
//!
//! Die Melodie sagt, welche Note dran ist, die Stimme nur, in welcher Oktave. Wie weit daneben
//! gesungen wird, ist deshalb gleich. Der Rhythmus bleibt der gesungene.
//!
//! **Zu frueh und zu spaet.** Beginnt ein Ton hoechstens [`EARLY`] vor der naechsten Note, meint er
//! schon sie. Beginnt er hoechstens [`LATE`] nach dem Ende der letzten, meint er noch sie. Haelt
//! jemand den Ton ueber die Note hinaus, bleibt er auf ihr, nach einer Pause der Melodie auch noch
//! [`LATE`] in die naechste Note hinein, hoechstens [`EARLY_SHARE`] von ihr. Erst ein neuer Ton
//! ohne Note faellt auf die Tonart zurueck.
//!
//! **Oktave.** Beim ersten Ton die naechste zur Stimme. Danach bleibt sie, solange die Note
//! hoechstens [`HOLD_OCTAVE`] neben der Stimme liegt. Sonst kippte ein Sprung nach oben fuer
//! jemanden, der fast eintoenig singt, nach unten.

use crate::rack::cue::Cue;
use crate::smooth::coef;

/// Fenster in Sekunden vor einer Note und nach ihrem Ende. Messung in ADR 0075.
pub const EARLY: f32 = 0.15;
pub const LATE: f32 = 0.15;
/// Ab dieser Pause in Sekunden trennt die Melodie zwei Noten, darunter sind sie gebunden.
const REST: f32 = 0.05;
/// Von einer Note faellt hoechstens dieser Teil an die naechste oder vorige, damit schnelle Laeufe
/// nicht zusammenfallen.
const EARLY_SHARE: f32 = 0.35;
/// Halbtoene, die eine Note neben der Stimme liegen darf, ehe die Oktave wechselt. 6 waere immer
/// die naechste.
pub const HOLD_OCTAVE: f32 = 9.0;
/// Verlaesst die Stimme ihre Mitte um so viele Halbtoene, ist es ein neuer Ton. Weiter reicht
/// kaum ein Vibrato.
const LEAP: f32 = 1.0;
/// So lange (Sekunden) muss ein Sprung der Stimme, eine andere Oktave oder eine andere Note
/// desselben Akkords gelten.
const SURE: f32 = 0.02;
const SURE_OCTAVE: f32 = 0.06;
/// So viele Halbtoene naeher muss eine andere Note eines Akkords liegen.
const NEARER: f32 = 0.5;
/// Die Mitte des gesungenen Tons folgt mit dieser Zeit in Sekunden.
const CENTRE: f32 = 0.08;

/// Haelt die laufende Note der Leitmelodie.
#[derive(Clone, Copy, Default)]
pub struct Guide {
    /// Laufende Note, wie sie in der Melodie steht. `None` zwischen den Noten.
    written: Option<i32>,
    /// Versatz der Stimme zur Melodie in Halbtoenen, ein Vielfaches von 12.
    octave: Option<i32>,
    /// Alter des gesungenen Tons in Sekunden.
    tone: f32,
    /// Note davor und Richtung, in die die Stimme von ihr wegsprang. `None` nach einer Pause.
    leap: Option<(i32, f32)>,
    /// Mitte des gesungenen Tons.
    centre: f32,
    /// So lange ist die Stimme schon ausserhalb ihrer Mitte.
    away: f32,
    /// So lange passt eine andere Oktave oder Note besser.
    better: f32,
}

impl Guide {
    /// Vergisst Ton und Oktave.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Neue Tonhoehe in Halbtoenen, `hop` Sekunden nach der vorigen. Gesucht wird die Note zur
    /// Stelle `at` des Aufrufs, `rate` sind Samples je Sekunde. `onset` gilt fuer den ersten Wert
    /// nach einer Pause, `late` sind die Sekunden, die er hinter dem Einsatz liegt,
    /// `exact` laesst die Oktave der Melodie stehen. `None` ohne Note.
    pub fn follow(
        &mut self,
        (cue, at, rate): (&Cue, i64, f32),
        pitch: f32,
        (onset, late): (bool, f32),
        exact: bool,
        hop: f32,
    ) -> Option<i32> {
        let was = self.written.filter(|_| !onset);
        self.listen(pitch, onset, hop);
        let frames = |secs: f32| (secs * rate) as i64;
        let now = cue.notes(at);
        let current = self.written;
        let coming = cue.next(at, frames(EARLY)).filter(|&(ahead, notes)| {
            // Es zaehlt der Abstand beim Einsatz des Tons, nicht der jetzige.
            let begun = ahead + frames(self.tone + late);
            let start = at + ahead - begun;
            let share = EARLY_SHARE * (cue.lasted(start) + begun) as f32;
            let time = cue.notes(start) == 0 || begun as f32 <= share;
            // Wer schon auf ihr ist und noch weiter rutscht, faellt nicht zurueck.
            let on = was.is_some_and(|n| notes >> n & 1 == 1);
            time && begun <= frames(EARLY) && (self.aims_at(notes) || on && false)
        });
        let notes = match coming {
            Some((_, notes)) => notes,
            // Nach einer Pause meint erst ein neuer Ton die neue Note, der alte klingt noch aus.
            None if current.is_some_and(|n| now >> n & 1 == 0 && fades(cue, at, n, rate)) => {
                return self.sounding(exact);
            }
            None if now != 0 => now,
            // Der Ton haelt ueber die Note hinaus.
            None if current.is_some() => return self.sounding(exact),
            None => {
                let ended = cue.last(at, frames(LATE + self.tone + late));
                ended.map_or(0, |(_, notes)| notes)
            }
        };
        if notes == 0 {
            return None;
        }
        self.choose(notes, pitch, exact, hop);
        self.sounding(exact)
    }

    /// Alter des gesungenen Tons in Sekunden.
    pub fn tone(&self) -> f32 {
        self.tone
    }

    /// Verfolgt, wann ein neuer Ton beginnt.
    fn listen(&mut self, pitch: f32, onset: bool, hop: f32) {
        self.tone += hop;
        let off = pitch - self.centre;
        if onset {
            (self.tone, self.leap, self.away) = (0.0, None, 0.0);
            (self.centre, self.written) = (pitch, None);
        } else if off.abs() < LEAP {
            self.away = 0.0;
            self.centre += off * coef(CENTRE, 1.0 / hop);
        } else {
            self.away += hop;
            if self.away >= SURE {
                self.leap = self.written.map(|n| (n, off));
                (self.tone, self.away) = (self.away, 0.0);
                (self.centre, self.written) = (pitch, None);
            }
        }
    }

    /// Ob ein Sprung der Stimme zur naechsten Note passt. Nach einer Pause passt jeder Ton.
    fn aims_at(&self, notes: u128) -> bool {
        let Some((from, way)) = self.leap else {
            return true;
        };
        pitches(notes).any(|n| (n - from) as f32 * way > 0.0)
    }

    fn sounding(&self, exact: bool) -> Option<i32> {
        let octave = if exact { 0 } else { self.octave.unwrap_or(0) };
        self.written.map(|n| n + octave)
    }

    /// Waehlt aus `notes` und haelt die Wahl, bis eine andere sicher besser passt.
    fn choose(&mut self, notes: u128, pitch: f32, exact: bool, hop: f32) {
        let miss = |n: i32| {
            let away = pitch - n as f32;
            let octave = if exact {
                0.0
            } else {
                12.0 * (away / 12.0).round()
            };
            (away - octave).abs()
        };
        let best = pitches(notes).min_by(|&a, &b| miss(a).total_cmp(&miss(b)));
        let Some(best) = best else {
            return;
        };
        let near = |n: i32| 12 * ((pitch - n as f32) / 12.0).round() as i32;
        let held = self.written.filter(|&n| notes >> n & 1 == 1);
        let note = held.unwrap_or(best);
        let octave = self.octave.unwrap_or_else(|| near(note));
        let off = (pitch - (note + octave) as f32).abs();
        let chord = notes.count_ones() > 1;
        let limit = if chord { 6.0 + NEARER } else { HOLD_OCTAVE };
        let wrong = off > limit || miss(best) + NEARER < miss(note);
        self.better = if wrong { self.better + hop } else { 0.0 };
        // Bei einem Wechsel der Note faellt auch der Wechsel der Oktave nicht auf.
        let change = wrong && (held.is_none() || self.better >= SURE_OCTAVE);
        if change {
            self.better = 0.0;
        }
        let note = if change { best } else { note };
        self.octave = Some(if change { near(note) } else { octave });
        self.written = Some(note);
    }
}

/// Ob bei `at` eine Note nach einer Pause noch jung ist, und `held` die letzte vor der Pause war.
/// Eine aeltere klingt nicht mehr aus, sonst hinge ein gehaltener Ton neben kurzen Noten fest.
fn fades(cue: &Cue, at: i64, held: i32, rate: f32) -> bool {
    let frames = |secs: f32| (secs * rate) as i64;
    let lasted = cue.lasted(at);
    let young = frames(LATE);
    if cue.notes(at) == 0 || lasted >= young {
        return false;
    }
    let before = at - lasted - 1;
    let rested = cue.lasted(before) >= frames(REST);
    let last = cue.last(before, i64::MAX);
    // Von einer kurzen Note bleibt auch hier der groessere Teil.
    let whole = lasted + cue.remains(at, frames(LATE / EARLY_SHARE));
    rested
        && last.is_some_and(|(_, notes)| notes >> held & 1 == 1)
        && lasted as f32 <= EARLY_SHARE * whole as f32
}

/// Die Noten einer Menge, tiefste zuerst.
fn pitches(mut notes: u128) -> impl Iterator<Item = i32> {
    std::iter::from_fn(move || {
        let lowest = notes.trailing_zeros() as i32;
        notes &= notes.checked_sub(1)?;
        Some(lowest)
    })
}
