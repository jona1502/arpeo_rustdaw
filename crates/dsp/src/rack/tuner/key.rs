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
}
