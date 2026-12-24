//! Werksketten: Startpunkte für Stimme, Instrumente und Summe.
//!
//! Genannt sind nur Regler, die von der Vorgabe abweichen. Die Pegel sind so gewählt, dass die Kette
//! bei üblichem Material etwa so laut ist wie ohne sie, ein Test in `app` misst das.
//!
//! Tune nennt schon die Regler "Modus", "Flex" und "Vibrato", die der Umbau der Tonhöhen Korrektur
//! mitbringt. Solange seine Tabelle sie nicht kennt, zählen sie nicht, es wirken "Tempo" und
//! "Natürlich".

use super::{Chain, ChainEffect};

type Values = &'static [(&'static str, f32)];

/// Eine Werkskette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FactoryChain {
    /// Name in der Liste.
    pub name: &'static str,
    /// Kurzname je Effekt mit Reglername und Wert.
    pub effects: &'static [(&'static str, Values)],
}

impl FactoryChain {
    /// Die Kette zum Laden.
    pub fn chain(&self) -> Chain {
        let effect = |(effect, values): &(&str, Values)| ChainEffect {
            effect: (*effect).to_owned(),
            bypass: false,
            values: values.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect(),
        };
        Chain {
            name: self.name.to_owned(),
            effects: self.effects.iter().map(effect).collect(),
        }
    }
}

/// Die Werksketten in der Reihenfolge der Liste.
pub fn factory() -> &'static [FactoryChain] {
    &CHAINS
}

const CHAINS: [FactoryChain; 9] = [
    FactoryChain {
        name: "Gesang natürlich",
        effects: &[
            (
                "Tune",
                &[
                    ("Modus", 0.0),
                    ("Tempo", 90.0),
                    ("Natürlich", 0.6),
                    ("Flex", 0.4),
                    ("Vibrato", 0.0),
                ],
            ),
            (
                "EQ",
                &[
                    ("Low Shelf Freq", 90.0),
                    ("Low Shelf Gain", -6.0),
                    ("Peak 1 Gain", -2.0),
                    ("Peak 1 Q", 1.2),
                    ("Peak 3 Freq", 4_000.0),
                    ("Peak 3 Q", 0.8),
                    ("Peak 3 Gain", 1.5),
                    ("High Shelf Freq", 10_000.0),
                    ("High Shelf Gain", 1.5),
                ],
            ),
            (
                "Vintage",
                &[
                    ("Bauart", 0.0),
                    ("Schwelle", -22.0),
                    ("Attack", 0.5),
                    ("Release", 0.4),
                    ("Farbe", 0.15),
                    ("Ausgleich", 4.0),
                ],
            ),
            (
                "DeEss",
                &[("Schwelle", -32.0), ("Ratio", 3.0), ("Modus", 1.0)],
            ),
            (
                "Plate",
                &[
                    ("Abklingen", 1_400.0),
                    ("Vorverz.", 25.0),
                    ("Hochpass", 220.0),
                    ("Mix", 0.1),
                ],
            ),
        ],
    },
    FactoryChain {
        name: "Gesang Pop",
        effects: &[
            (
                "Tune",
                &[
                    ("Modus", 0.0),
                    ("Tempo", 25.0),
                    ("Natürlich", 0.3),
                    ("Flex", 0.1),
                    ("Vibrato", 0.0),
                ],
            ),
            (
                "Pre 73",
                &[
                    ("Hochpass", 2.0),
                    ("Tiefen Freq", 2.0),
                    ("Tiefen", 1.0),
                    ("Mitten Freq", 3.0),
                    ("Mitten", 2.0),
                    ("Höhen", 2.5),
                    ("Drive", 0.3),
                    ("Ausgang", -1.0),
                ],
            ),
            ("V Comp", &[("Stärke", 0.5)]),
            ("DeEss", &[("Schwelle", -32.0), ("Modus", 1.0)]),
            ("Exciter", &[("Frequenz", 5_000.0), ("Höhen", 0.25)]),
            (
                "Delay",
                &[
                    ("Zeit", 280.0),
                    ("Feedback", 0.25),
                    ("Mix", 0.08),
                    ("Ping Pong", 1.0),
                    ("Dämpfung", 4_000.0),
                ],
            ),
            (
                "Plate",
                &[
                    ("Abklingen", 1_800.0),
                    ("Vorverz.", 30.0),
                    ("Hochpass", 250.0),
                    ("Mix", 0.12),
                ],
            ),
        ],
    },
    FactoryChain {
        name: "Gesang hart",
        effects: &[
            (
                "Tune",
                &[
                    ("Modus", 1.0),
                    ("Tempo", 0.0),
                    ("Natürlich", 0.0),
                    ("Flex", 0.0),
                    ("Vibrato", 0.0),
                ],
            ),
            (
                "EQ",
                &[
                    ("Low Shelf Freq", 120.0),
                    ("Low Shelf Gain", -9.0),
                    ("Peak 1 Gain", -3.0),
                    ("Peak 3 Freq", 4_500.0),
                    ("Peak 3 Q", 0.8),
                    ("Peak 3 Gain", 2.5),
                    ("High Shelf Freq", 10_000.0),
                    ("High Shelf Gain", 3.0),
                ],
            ),
            ("V Comp", &[("Stärke", 0.65)]),
            ("DeEss", &[("Schwelle", -34.0), ("Modus", 1.0)]),
            (
                "Frische",
                &[
                    ("Bass", 0.0),
                    ("Tiefmitten", 0.0),
                    ("Mitten", 0.1),
                    ("Präsenz", 0.25),
                    ("Luft", 0.35),
                    ("Breite", 1.0),
                ],
            ),
            (
                "Delay",
                &[
                    ("Zeit", 250.0),
                    ("Feedback", 0.3),
                    ("Mix", 0.12),
                    ("Ping Pong", 1.0),
                    ("Dämpfung", 5_000.0),
                ],
            ),
            (
                "Plate",
                &[
                    ("Abklingen", 2_200.0),
                    ("Vorverz.", 20.0),
                    ("Hochpass", 300.0),
                    ("Mix", 0.14),
                ],
            ),
        ],
    },
    FactoryChain {
        name: "Rap",
        effects: &[
            (
                "Tune",
                &[
                    ("Modus", 0.0),
                    ("Tempo", 40.0),
                    ("Natürlich", 0.4),
                    ("Flex", 0.6),
                    ("Vibrato", 0.0),
                ],
            ),
            (
                "Pre 73",
                &[
                    ("Hochpass", 2.0),
                    ("Mitten Freq", 3.0),
                    ("Mitten", 2.5),
                    ("Höhen", 1.5),
                    ("Drive", 0.45),
                    ("Ausgang", -1.5),
                ],
            ),
            (
                "Vintage",
                &[
                    ("Bauart", 1.0),
                    ("Schwelle", -22.0),
                    ("Attack", 0.3),
                    ("Release", 0.2),
                    ("Farbe", 0.3),
                    ("Ausgleich", 8.0),
                ],
            ),
            ("DeEss", &[("Schwelle", -32.0), ("Modus", 1.0)]),
            ("Exciter", &[("Frequenz", 4_000.0), ("Höhen", 0.2)]),
            ("Raum", &[("Raum", 0.0), ("Hochpass", 200.0), ("Mix", 0.06)]),
        ],
    },
    FactoryChain {
        name: "Sprache",
        effects: &[
            (
                "EQ",
                &[
                    ("Low Shelf Freq", 80.0),
                    ("Low Shelf Gain", -12.0),
                    ("Peak 1 Freq", 250.0),
                    ("Peak 1 Gain", -2.0),
                    ("Peak 3 Freq", 3_500.0),
                    ("Peak 3 Q", 0.8),
                    ("Peak 3 Gain", 2.0),
                ],
            ),
            ("V Comp", &[("Stärke", 0.45), ("Gate", -50.0)]),
            ("DeEss", &[("Schwelle", -32.0), ("Modus", 1.0)]),
            ("Limiter", &[("Ceiling", -1.5)]),
        ],
    },
    FactoryChain {
        name: "Drum Bus",
        effects: &[
            (
                "EQ",
                &[
                    ("Low Shelf Freq", 70.0),
                    ("Low Shelf Gain", 1.5),
                    ("Peak 1 Freq", 350.0),
                    ("Peak 1 Gain", -2.0),
                    ("High Shelf Freq", 10_000.0),
                    ("High Shelf Gain", 1.5),
                ],
            ),
            (
                "Vintage",
                &[
                    ("Bauart", 2.0),
                    ("Schwelle", -18.0),
                    ("Ratio", 1.0),
                    ("Attack", 0.7),
                    ("Release", 0.2),
                    ("Ausgleich", 2.0),
                ],
            ),
            ("Trans", &[("Anschlag", 0.2)]),
            ("Band", &[("Wow", 0.0), ("Flutter", 0.0)]),
            ("Limiter", &[("Ceiling", -1.0)]),
        ],
    },
    FactoryChain {
        name: "Bass",
        effects: &[
            (
                "EQ",
                &[
                    ("Low Shelf Freq", 70.0),
                    ("Low Shelf Gain", 1.5),
                    ("Peak 1 Freq", 250.0),
                    ("Peak 1 Gain", -2.5),
                    ("Peak 2 Freq", 900.0),
                    ("Peak 2 Gain", 1.5),
                ],
            ),
            (
                "Vintage",
                &[
                    ("Bauart", 3.0),
                    ("Schwelle", -22.0),
                    ("Attack", 0.5),
                    ("Release", 0.4),
                    ("Farbe", 0.35),
                    ("Ausgleich", 3.0),
                ],
            ),
            ("R Bass", &[("Obertöne", 0.25), ("Ausgang", -1.0)]),
        ],
    },
    FactoryChain {
        name: "Akustikgitarre",
        effects: &[
            (
                "EQ",
                &[
                    ("Low Shelf Freq", 90.0),
                    ("Low Shelf Gain", -5.0),
                    ("Peak 1 Freq", 220.0),
                    ("Peak 1 Gain", -2.0),
                    ("High Shelf Freq", 9_000.0),
                    ("High Shelf Gain", 1.5),
                ],
            ),
            (
                "Vintage",
                &[
                    ("Bauart", 0.0),
                    ("Schwelle", -20.0),
                    ("Attack", 0.6),
                    ("Farbe", 0.15),
                    ("Ausgleich", 4.0),
                ],
            ),
            ("Konsole", &[("Drive", 0.25), ("Übersprechen", 0.0)]),
            ("Raum", &[("Raum", 1.0), ("Hochpass", 150.0), ("Mix", 0.1)]),
        ],
    },
    FactoryChain {
        name: "Mastering",
        effects: &[
            (
                "P1 EQ",
                &[
                    ("Tiefen +", 1.5),
                    ("Tiefen -", 1.0),
                    ("Höhen +", 1.5),
                    ("Röhre", 0.15),
                ],
            ),
            (
                "Vintage",
                &[
                    ("Bauart", 2.0),
                    ("Schwelle", -14.0),
                    ("Ratio", 0.0),
                    ("Attack", 0.7),
                    ("Farbe", 0.15),
                    ("Ausgleich", 1.0),
                ],
            ),
            ("S Breite", &[("Breite hoch", 1.1), ("Mono unter", 110.0)]),
            ("Maxi", &[("Schwelle", -4.0)]),
        ],
    },
];
