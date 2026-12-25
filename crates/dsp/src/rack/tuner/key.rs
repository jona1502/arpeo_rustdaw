//! Erkennung der Tonart aus den gesungenen Noten.
//!
//! Jede gehaltene Note zaehlt mit ihrer Dauer. Aus den letzten Noten entsteht eine Verteilung der
//! zwoelf Tonklassen, die gegen Profile fuer 24 Tonarten gehalten wird. Das Ergebnis sind
//! Wahrscheinlichkeiten. Schlusstoene einer Phrase sprechen zusaetzlich fuer ihren Grundton.
//!
//! Dur und sein paralleles Moll haben dieselben Toene. Eine Verwechslung der beiden aendert an der
//! Korrektur nichts, deshalb entscheidet die Summe beider ueber den Vorrat. Eine Tonart eine Quinte
//! daneben hat dagegen einen falschen Ton. Solange so eine Tonart noch infrage kommt, bleiben ihre
//! Toene erlaubt. Der Vorrat beginnt also chromatisch und wird enger, je klarer es wird.
//!
//! Gerechnet wird nur am Ende einer Note, der Aufwand ist fest.

use super::melody::{Melody, Patience, allowed};

/// Haeufigkeit der Tonklassen ab dem Grundton in Dur und Moll, in Anlehnung an veroeffentlichte
/// Auszaehlungen, mit einem Sockel fuer leiterfremde Toene.
const PROFILES: [[f32; 12]; 2] = [
    [
        0.225, 0.012, 0.125, 0.015, 0.155, 0.095, 0.018, 0.200, 0.014, 0.085, 0.014, 0.075,
    ],
    [
        0.215, 0.012, 0.110, 0.135, 0.016, 0.100, 0.016, 0.200, 0.075, 0.016, 0.080, 0.036,
    ],
];
/// Wahrscheinlichkeit eines Schlusstons je Stufe in Dur und Moll.
const ENDINGS: [[f32; 12]; 2] = [
    [
        0.46, 0.01, 0.08, 0.01, 0.15, 0.03, 0.01, 0.17, 0.01, 0.03, 0.01, 0.03,
    ],
    [
        0.46, 0.01, 0.08, 0.14, 0.01, 0.03, 0.01, 0.17, 0.02, 0.01, 0.05, 0.01,
    ],
];
/// Toene in Dur als Bits ab dem Grundton.
const MAJOR: u16 = 0b1010_1011_0101;
const ALL: u16 = 0b1111_1111_1111;
/// So viele Noten zaehlen, jede aeltere ein wenig weniger.
const NOTES: usize = 96;
const FADE: f32 = 0.985;
/// Kuerzere Noten zaehlen nicht, laengere als die zweite Zahl nicht mehr (Sekunden).
const LENGTH: (f32, f32) = (0.07, 0.8);
/// So viel Gewicht behalten die Noten von vor einem `reset` zusammen hoechstens. Sie sagen gleich
/// beim ersten Ton, wie weit die Stimme danebenliegt, und eine andere Stimme zaehlt trotzdem bald
/// mehr.
const KEPT: f32 = 5.0;
/// Ab diesem Gewicht darf das Gehoerte einem vorgegebenen Versatz widersprechen, wenn um diesen
/// Anteil mehr Noten zu seinem eigenen passen.
const DISPUTE: (f32, f32) = (3.0, 0.4);
/// Ab dieser Dauer zaehlt die laufende Note mit (Sekunden).
const SOON: f32 = 0.2;
/// Gewicht einer Note von einer Sekunde und eines Schlusstons.
const WEIGHT: f32 = 1.6;
const END_WEIGHT: f32 = 0.5;
/// So lange Stille macht den Ton davor zum Schlusston (Sekunden).
const REST: f32 = 0.25;
/// Ein Ton kommt in den Vorrat, wenn Tonarten mit ihm so wahrscheinlich sind, und geht wieder.
const ENTER: f32 = 0.05;
const LEAVE: f32 = 0.02;
/// Anteil und Anzahl, ab denen ein gesungener Ton trotz Tonart bleibt, etwa der Leitton in Moll.
const OWN: (f32, usize) = (0.07, 3);
/// Ab dieser Sicherheit gilt die Tonart, unter der zweiten gilt sie nicht mehr.
const SURE: (f32, f32) = (0.9, 0.5);
/// Ab diesem Gewicht darf eine Stimme auch um mehr als einen halben Halbton danebenliegen. Dann
/// muss der Anteil passender Noten um die zweite Zahl je Halbton groesser sein.
const FAR: (f32, f32) = (2.0, 0.3);
/// Die Verstimmung der Stimme zaehlt ab diesem Gewicht und dieser Einigkeit.
const TUNED: (f32, f32) = (1.5, 0.6);
const PATIENCE: Patience = Patience {
    step: 0.03,
    sway: 0.09,
    most: 0.15,
};

/// Eine Tonart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    /// Grundton, 0 ist C.
    pub root: u8,
    /// Moll statt Dur.
    pub minor: bool,
}

#[derive(Clone, Copy, Default)]
struct Sung {
    /// Mittlere Tonhoehe in Halbtoenen.
    pitch: f32,
    weight: f32,
    last: bool,
}

/// Verstimmung aller Toene bis zu einem halben Halbton, `None` ohne Einigkeit.
fn agreement(sung: impl Iterator<Item = (Sung, f32)>) -> Option<f32> {
    let (mut re, mut im, mut all) = (0.0f32, 0.0f32, 0.0f32);
    for (s, w) in sung {
        let (sin, cos) = (std::f32::consts::TAU * s.pitch.fract()).sin_cos();
        re += w * cos;
        im += w * sin;
        all += w;
    }
    (re.hypot(im) > TUNED.1 * all && all > TUNED.0).then(|| im.atan2(re) / std::f32::consts::TAU)
}

/// Ob die Stimme statt um `near` einen Halbton weiter daneben liegt.
fn farther(near: f32, sung: impl Iterator<Item = (Sung, f32)> + Clone, notes: u16) -> f32 {
    // Wer genau auf Halbtoenen singt, trifft wohl, und die eingestellte Tonleiter passt nicht.
    let doubt = FAR.1 + 2.0 * (0.2 - near.abs()).max(0.0);
    let all: f32 = sung.clone().map(|(_, w)| w).sum();
    let value = |off: f32| {
        let fits = (sung.clone())
            .filter(|(s, _)| allowed((s.pitch - off).round() as i32, notes))
            .map(|(_, w)| w)
            .sum::<f32>();
        fits / all - doubt * off.abs()
    };
    [near - 1.0, near + 1.0]
        .into_iter()
        .filter(|o| o.abs() < 1.35)
        .fold(
            near,
            |best, o| if value(o) > value(best) { o } else { best },
        )
}

/// Sammelt alle Noten einer Aufnahme, jede zaehlt gleich. Nicht fuer den Audio Thread.
#[derive(Default)]
pub struct Whole {
    sung: Vec<Sung>,
    seen: usize,
}

impl Whole {
    /// Nach jeder Auswertung von `finder`.
    pub fn note_down(&mut self, finder: &KeyFinder) {
        let finished = finder.finished();
        if finished > self.seen {
            self.sung.push(finder.sung[(finished - 1) % NOTES]);
            self.seen = finished;
        }
    }

    /// Wie [`KeyFinder::lean`], aber ueber alles. `None` ohne klares Ergebnis.
    pub fn lean(&self, notes: u16) -> Option<f32> {
        let sung = || self.sung.iter().map(|s| (*s, s.weight));
        let near = agreement(sung())?;
        Some(farther(near, sung(), notes))
    }
}

/// Hoert die Tonhoehe mit und fuehrt die Tonart nach.
pub struct KeyFinder {
    melody: Melody,
    /// Summe und Dauer der laufenden Note.
    sum: f32,
    secs: f32,
    quiet: f32,
    sung: [Sung; NOTES],
    count: usize,
    logs: [[[f32; 12]; 2]; 2],
    notes: u16,
    key: Option<Key>,
    sure: f32,
    offset: f32,
    /// Ob die laufende Note schon eingetragen ist.
    open: bool,
    /// Ob die Toene sich ueber die Verstimmung einig sind.
    agreed: bool,
}

impl KeyFinder {
    pub fn new() -> Self {
        let ln = |t: [[f32; 12]; 2]| t.map(|row| row.map(f32::ln));
        Self {
            melody: Melody::default(),
            sum: 0.0,
            secs: 0.0,
            quiet: 0.0,
            sung: [Sung::default(); NOTES],
            count: 0,
            logs: [ln(PROFILES), ln(ENDINGS)],
            notes: ALL,
            key: None,
            sure: 0.0,
            offset: 0.0,
            open: false,
            agreed: false,
        }
    }

    pub fn reset(&mut self) {
        let logs = self.logs;
        *self = Self {
            logs,
            ..Self::new()
        };
    }

    /// Beginnt von vorn, behaelt aber die letzten Noten, siehe [`KEPT`].
    pub fn rest(&mut self) {
        let (mut sung, count) = (self.sung, self.count);
        let all: f32 = self.recent().map(|(_, w)| w).sum();
        let scale = KEPT / all.max(KEPT);
        for s in &mut sung {
            s.weight *= scale;
        }
        self.reset();
        (self.sung, self.count) = (sung, count);
        self.tune();
    }

    /// Verschiebt alle gemerkten Noten um Halbtoene, wenn die Stimmung sich aendert.
    pub fn shift(&mut self, semis: f32) {
        for s in &mut self.sung {
            s.pitch += semis;
        }
        self.sum += semis * self.secs;
    }

    /// Erlaubte Toene, Bit 0 ist C.
    pub fn notes(&self) -> u16 {
        self.notes
    }

    pub fn key(&self) -> Option<Key> {
        self.key
    }

    /// Wahrscheinlichkeit des besten Vorrats von 0 bis 1.
    pub fn sure(&self) -> f32 {
        self.sure
    }

    /// Verstimmung der Stimme in Halbtoenen, 0 solange sie nicht eindeutig ist.
    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// Verstimmung gegen einen festen Vorrat, bis etwa 1.3 Halbtoene. Wer jeden Ton gleich weit
    /// daneben singt, trifft um diesen Weg verschoben viel oefter Noten des Vorrats. Lassen die
    /// Noten es offen, gilt der kleinste Weg.
    /// 0, solange zu wenig gesungen ist oder die Toene sich nicht einig sind.
    pub fn lean(&self, notes: u16) -> f32 {
        let all: f32 = self.recent().map(|(_, w)| w).sum();
        if all < FAR.0 {
            return if self.offset.abs() < 0.35 {
                self.offset
            } else {
                0.0
            };
        }
        if !self.agreed {
            return 0.0;
        }
        farther(self.offset, self.recent(), notes)
    }

    /// Ob das Gehoerte klar gegen den Versatz `given` spricht, etwa weil eine andere Stimme singt.
    pub fn disputes(&self, given: f32, notes: u16) -> bool {
        let all: f32 = self.recent().map(|(_, w)| w).sum();
        let fits = |off: f32| {
            (self.recent())
                .filter(|(s, _)| {
                    let at = s.pitch - off;
                    (at - at.round()).abs() < 0.3 && allowed(at.round() as i32, notes)
                })
                .map(|(_, w)| w)
                .sum::<f32>()
        };
        all > DISPUTE.0 && fits(self.lean(notes)) > fits(given) + DISPUTE.1 * all
    }

    /// Eine Auswertung der Erkennung, `None` ohne Ton.
    pub fn hear(&mut self, pitch: Option<f32>, hop: f32) {
        let Some(pitch) = pitch else {
            let before = self.quiet;
            self.quiet += hop;
            if before == 0.0 {
                self.finish();
                self.melody.clear();
            }
            if before < REST && self.quiet >= REST && self.count > 0 {
                self.sung[(self.count - 1) % NOTES].last = true;
                self.decide();
            }
            return;
        };
        self.quiet = 0.0;
        if self.melody.follow(pitch - self.offset, ALL, PATIENCE, hop) {
            self.finish();
        }
        // Das Gleiten zur naechsten Note gehoert zu keiner von beiden.
        if !self.melody.wavers() && self.melody.age() > 0.03 {
            self.sum += pitch * hop;
            self.secs += hop;
            // Ein langer Ton zaehlt schon, bevor er zu Ende ist.
            if !self.open && self.secs >= SOON {
                self.put(self.sum / self.secs, self.secs);
                self.open = true;
            }
        }
    }

    /// Traegt die laufende Note ein.
    fn finish(&mut self) {
        let (sum, secs) = (self.sum, self.secs);
        (self.sum, self.secs) = (0.0, 0.0);
        if secs < LENGTH.0 {
            return;
        }
        if std::mem::take(&mut self.open) {
            self.count -= 1;
        }
        self.put(sum / secs, secs);
    }

    fn put(&mut self, pitch: f32, secs: f32) {
        self.sung[self.count % NOTES] = Sung {
            pitch,
            weight: WEIGHT * secs.min(LENGTH.1).sqrt(),
            last: false,
        };
        self.count += 1;
        self.decide();
    }

    /// Die letzten Noten, neueste zuerst, mit ihrem Gewicht nach dem Vergessen.
    fn recent(&self) -> impl Iterator<Item = (Sung, f32)> + Clone {
        let mut fade = 1.0;
        (1..=self.count.min(NOTES)).map(move |back| {
            let s = self.sung[(self.count - back) % NOTES];
            fade *= FADE;
            (s, s.weight * fade)
        })
    }

    fn tune(&mut self) {
        let agreed = agreement(self.recent());
        self.agreed = agreed.is_some();
        self.offset = agreed.unwrap_or(0.0);
    }

    /// Anzahl der Noten, die zu Ende sind.
    fn finished(&self) -> usize {
        self.count - usize::from(self.open)
    }

    fn decide(&mut self) {
        self.tune();
        let (mut share, mut ends, mut times) = ([0.0f32; 12], [0.0f32; 12], [0usize; 12]);
        for (s, w) in self.recent() {
            // Zwischen zwei Noten zaehlt der Ton fuer beide.
            let at = s.pitch - self.offset;
            let low = at.floor();
            let part = ((at - low - 0.25) / 0.5).clamp(0.0, 1.0);
            let class = (low as i32).rem_euclid(12) as usize;
            for (class, w) in [(class, w * (1.0 - part)), ((class + 1) % 12, w * part)] {
                share[class] += w;
                times[class] += usize::from(w > 0.1);
                if s.last {
                    ends[class] += END_WEIGHT * w;
                }
            }
        }
        let score = |root: usize, mode: usize| -> f32 {
            (0..12)
                .map(|step| {
                    let class = (root + step) % 12;
                    share[class] * self.logs[0][mode][step] + ends[class] * self.logs[1][mode][step]
                })
                .sum()
        };
        let mut chance: [[f32; 2]; 12] =
            std::array::from_fn(|root| std::array::from_fn(|mode| score(root, mode)));
        let top = chance.iter().flatten().copied().fold(f32::MIN, f32::max);
        for c in chance.iter_mut().flatten() {
            *c = (*c - top).exp();
        }
        let sum: f32 = chance.iter().flatten().sum();
        // Dur und paralleles Moll zusammen, der Index ist der Grundton in Dur.
        let sets: [f32; 12] =
            std::array::from_fn(|root| (chance[root][0] + chance[(root + 9) % 12][1]) / sum);
        let total: f32 = share.iter().sum();
        let mut notes = 0;
        for class in 0..12usize {
            let likely: f32 = (0..12)
                .filter(|root| MAJOR >> ((class + 12 - root) % 12) & 1 == 1)
                .map(|root| sets[root])
                .sum();
            let had = self.notes >> class & 1 == 1;
            let own = share[class] > OWN.0 * total && times[class] >= OWN.1;
            if likely > if had { LEAVE } else { ENTER } || own {
                notes |= 1 << class;
            }
        }
        self.notes = notes;
        let (best, sure) = sets
            .iter()
            .enumerate()
            .fold((0, 0.0), |m, (i, &s)| if s > m.1 { (i, s) } else { m });
        self.sure = sure;
        let set_of = |key: Key| (usize::from(key.root) + if key.minor { 3 } else { 0 }) % 12;
        let known = self.key.map(set_of);
        if sure > SURE.0 {
            // Zwischen Dur und Moll entscheidet ein deutlicher Vorsprung, sonst bleibt es dabei.
            let (major, minor) = (chance[best][0], chance[(best + 9) % 12][1]);
            let was_minor = self.key.filter(|_| known == Some(best)).map(|k| k.minor);
            let minor = match was_minor {
                Some(true) => major < 2.0 * minor,
                Some(false) => minor > 2.0 * major,
                None => minor > major,
            };
            self.key = Some(Key {
                root: if minor { (best + 9) % 12 } else { best } as u8,
                minor,
            });
        } else if known.is_some_and(|set| sets[set] < SURE.1) {
            self.key = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOP: f32 = 0.002;

    pub struct Dice(u32);

    impl Dice {
        fn roll(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as f32 / u32::MAX as f32
        }

        fn pick(&mut self, weights: &[f32]) -> usize {
            let mut left = self.roll() * weights.iter().sum::<f32>();
            for (i, w) in weights.iter().enumerate() {
                left -= w;
                if left <= 0.0 {
                    return i;
                }
            }
            weights.len() - 1
        }
    }

    /// Zufaellige Melodie: Schritte in der Leiter, Phrasen mit Schluss, Durchgangstoene. Liefert je
    /// Note Hoehe, Dauer und Pause danach.
    fn melody(key: Key, secs: f32, foreign: f32, dice: &mut Dice) -> Vec<(i32, f32, f32)> {
        let steps: [i32; 7] = if key.minor {
            [0, 2, 3, 5, 7, 8, 10]
        } else {
            [0, 2, 4, 5, 7, 9, 11]
        };
        let height = |d: i32| {
            55 + (i32::from(key.root) + 5) % 12
                + 12 * d.div_euclid(7)
                + steps[d.rem_euclid(7) as usize]
        };
        let (mut out, mut at, mut time) = (Vec::new(), [0, 2, 4][dice.pick(&[2.0, 1.0, 2.0])], 0.0);
        while time < secs {
            let len = 4 + dice.pick(&[1.0; 5]);
            for i in 0..=len {
                let end = i == len;
                if end {
                    let goal = [0, 4, 2, 1][dice.pick(&[5.0, 2.0, 2.0, 1.0])];
                    at = goal + 7 * ((at - goal) as f32 / 7.0).round() as i32;
                } else {
                    at += [-3, -2, -1, 0, 1, 2, 3, 4]
                        [dice.pick(&[0.5, 1.5, 4.0, 2.0, 4.0, 1.5, 0.4, 0.4])];
                    at = at.clamp(-4, 9);
                }
                let long = if end { 0.7 } else { 0.0 };
                let secs = [0.14, 0.22, 0.35, 0.5][dice.pick(&[2.0, 4.0, 3.0, 1.0])] + long;
                let pause = if end { 0.5 } else { 0.0 };
                if !end && dice.roll() < foreign {
                    out.push((height(at) + 1, 0.12, 0.0));
                    time += 0.12;
                }
                out.push((height(at), secs, pause));
                time += secs + pause;
            }
        }
        out
    }

    struct Outcome {
        exact: bool,
        same: bool,
        /// Zeit bis zur ersten Entscheidung.
        first: Option<f32>,
        /// Richtige Noten, die zum Zeitpunkt ihres Klangs nicht erlaubt waren.
        moved: usize,
        notes: usize,
    }

    fn trial(key: Key, secs: f32, off: f32, foreign: f32, dice: &mut Dice) -> Outcome {
        let mut finder = KeyFinder::new();
        let scale = if key.minor {
            (key.root + 3) % 12
        } else {
            key.root
        };
        let (mut time, mut last, mut first) = (0.0f32, None, None);
        let (mut moved, mut notes) = (0, 0);
        for (note, secs, pause) in melody(key, secs, foreign, dice) {
            let own = MAJOR >> (note - i32::from(scale)).rem_euclid(12) & 1 == 1;
            notes += usize::from(own);
            moved += usize::from(own && !super::super::melody::allowed(note, finder.notes()));
            let wrong = off + 0.12 * (dice.roll() * 2.0 - 1.0);
            let from = last.unwrap_or(note as f32 - 1.0);
            for i in 0..(secs / HOP) as usize {
                let t = i as f32 * HOP;
                let glide = (from - note as f32) * (1.0 - t / 0.05).max(0.0);
                let depth = 0.35 * ((t - 0.15) / 0.2).clamp(0.0, 1.0);
                let sway = depth * (std::f32::consts::TAU * 5.6 * t).sin();
                finder.hear(Some(note as f32 + wrong + glide + sway), HOP);
            }
            for _ in 0..(pause / HOP) as usize {
                finder.hear(None, HOP);
            }
            last = (pause == 0.0).then_some(note as f32);
            time += secs + pause;
            if finder.key().is_some() && first.is_none() {
                first = Some(time);
            }
        }
        let found = finder.key();
        let set = |k: Key| (k.root + if k.minor { 3 } else { 0 }) % 12;
        Outcome {
            exact: found == Some(key),
            same: found.map(set) == Some(set(key)),
            first,
            moved,
            notes,
        }
    }

    /// Ergebnisse ueber alle 24 Tonarten: Anteil genau, gleicher Vorrat, falscher Vorrat,
    /// verschobene Noten, mittlere Zeit bis zur Entscheidung.
    fn survey(secs: f32, rounds: usize) -> [f32; 5] {
        let mut dice = Dice(4_711);
        let mut all = Vec::new();
        for i in 0..24 * rounds {
            let key = Key {
                root: (i % 12) as u8,
                minor: i / 12 % 2 == 1,
            };
            let off = (dice.roll() * 2.0 - 1.0) * 0.4;
            all.push(trial(key, secs, off, 0.06, &mut dice));
        }
        let n = all.len() as f32;
        let part = |f: &dyn Fn(&Outcome) -> bool| all.iter().filter(|o| f(o)).count() as f32 / n;
        let times: Vec<f32> = all.iter().filter_map(|o| o.first).collect();
        let moved = all.iter().map(|o| o.moved).sum::<usize>() as f32;
        [
            part(&|o| o.exact),
            part(&|o| o.same),
            part(&|o| o.first.is_some() && !o.same),
            moved / all.iter().map(|o| o.notes).sum::<usize>() as f32,
            times.iter().sum::<f32>() / times.len().max(1) as f32,
        ]
    }

    #[test]
    #[ignore = "Messung"]
    fn key_table() {
        for secs in [5.0, 10.0, 20.0, 40.0] {
            let [exact, same, wrong, moved, time] = survey(secs, 20).map(|v| v * 100.0);
            println!(
                "{secs:2} s: Tonart {exact:.1} %, Vorrat {same:.1} %, falsch oder verloren {wrong:.1} %, verschoben {moved:.2} %, nach {:.1} s",
                time / 100.0
            );
        }
    }

    #[test]
    fn finds_the_key_of_most_melodies_and_spares_right_notes() {
        for (secs, least) in [(5.0, 0.35), (10.0, 0.75), (20.0, 0.95)] {
            let [_, same, wrong, moved, _] = survey(secs, 3);
            assert!(
                same > least && wrong < 0.06 && moved < 0.002,
                "{secs}: {same} {wrong} {moved}"
            );
        }
    }

    fn sing(finder: &mut KeyFinder, notes: &[f32], secs: f32) {
        for &note in notes {
            for _ in 0..(secs / HOP) as usize {
                finder.hear(Some(note), HOP);
            }
        }
        for _ in 0..200 {
            finder.hear(None, HOP);
        }
    }

    /// C, D, E, G und A gehoeren zu C, G und F Dur. Ohne F, Fis, B und H bleibt die Quinte offen,
    /// und keiner dieser Toene darf verschoben werden.
    #[test]
    fn an_open_fifth_keeps_both_notes() {
        let mut finder = KeyFinder::new();
        for _ in 0..4 {
            sing(
                &mut finder,
                &[60.0, 62.0, 64.0, 67.0, 69.0, 67.0, 64.0, 62.0],
                0.3,
            );
        }
        let notes = finder.notes();
        for class in [0, 2, 4, 5, 6, 7, 9, 11] {
            assert!(notes >> class & 1 == 1, "{class} {notes:012b}");
        }
    }

    #[test]
    fn silence_changes_nothing_and_reset_forgets() {
        let mut finder = KeyFinder::new();
        let scale = [
            60.0, 62.0, 64.0, 65.0, 67.0, 69.0, 71.0, 72.0, 67.0, 64.0, 60.0,
        ];
        for _ in 0..3 {
            sing(&mut finder, &scale, 0.3);
        }
        let before = (finder.key(), finder.notes(), finder.sure());
        assert_eq!(
            (before.0, before.1),
            (
                Some(Key {
                    root: 0,
                    minor: false
                }),
                MAJOR
            )
        );
        for _ in 0..30_000 {
            finder.hear(None, HOP);
        }
        assert_eq!((finder.key(), finder.notes(), finder.sure()), before);
        finder.reset();
        assert_eq!((finder.key(), finder.notes()), (None, ALL));
    }

    #[test]
    fn a_new_key_replaces_the_old_one_and_a_leading_note_stays() {
        let mut finder = KeyFinder::new();
        let minor = [
            57.0, 59.0, 60.0, 62.0, 64.0, 65.0, 68.0, 69.0, 68.0, 69.0, 64.0, 57.0,
        ];
        for _ in 0..3 {
            sing(&mut finder, &minor, 0.3);
        }
        // Gis steht nicht in A Moll, wird aber oft gesungen.
        assert!(finder.notes() >> 8 & 1 == 1, "{:012b}", finder.notes());
        let other = [
            61.0, 63.0, 65.0, 66.0, 68.0, 70.0, 72.0, 73.0, 68.0, 65.0, 61.0,
        ];
        for _ in 0..12 {
            sing(&mut finder, &other, 0.3);
        }
        assert_eq!(
            finder.key(),
            Some(Key {
                root: 1,
                minor: false
            })
        );
    }

    /// Alle Toene gleich weit daneben: der Weg zum festen Vorrat ist eindeutig.
    #[test]
    fn a_steady_miss_shows_against_a_fixed_scale() {
        let tune = [60.0, 62.0, 64.0, 65.0, 64.0, 62.0, 67.0, 69.0, 67.0, 60.0];
        for off in [-1.2, -0.8, -0.5, -0.3, 0.0, 0.3, 0.5, 0.8, 1.2] {
            let mut finder = KeyFinder::new();
            sing(&mut finder, &tune.map(|n| n + off), 0.4);
            let lean = finder.lean(MAJOR);
            assert!((lean - off).abs() < 0.06, "{off}: {lean}");
            // Chromatisch bleibt offen, ob es mehr als ein halber Halbton ist.
            assert!(finder.lean(ALL).abs() < 0.51);
        }
    }

    /// Leiterfremde Toene einer sauberen Stimme sind keine Verstimmung.
    #[test]
    fn foreign_notes_are_no_miss() {
        let tune = [60.0, 63.0, 65.0, 66.0, 67.0, 70.0, 72.0, 63.0, 60.0];
        let mut finder = KeyFinder::new();
        sing(&mut finder, &tune, 0.4);
        assert!(finder.lean(MAJOR).abs() < 0.05, "{}", finder.lean(MAJOR));
    }
}
