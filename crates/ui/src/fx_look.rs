//! Aussehen der Effektfenster als reine Beschreibung, ohne gpui (ADR 0070).
//!
//! Alle Fenster folgen demselben Aufbau: oben die Hauptwahl und die Anzeige, darunter Karten mit
//! Reglern, das Wichtigste zuerst, "Ausgang" immer unten rechts. Ein [`Look`] nennt dafür nur
//! Namen aus der Reglertabelle. [`Plan`] macht daraus Karten auf einem Raster aus gleich breiten
//! Spalten, [`crate::popup::fx_layout`] zeichnet ihn. Ein Effekt ohne Beschreibung bekommt eine
//! Karte mit allen Reglern und eine mit dem Ausgang.
//!
//! Ein Name, den die Tabelle nicht kennt, fällt weg. Ein Regler, den die Beschreibung nicht nennt,
//! steht in einer Karte "Weitere". So geht nie einer verloren.

use crate::design::DROPDOWN_H;
use crate::fx_params::{Control, FxKind, FxParam};
use crate::instrument::{SAMPLER, SYNTH};
use crate::popup::effect_logic::EFFECT_TITLE_H;
use crate::tune::TuneMap;
use crate::widgets::knob::{KNOB_H, KNOB_LARGE_H, KNOB_STAR_H, KnobSpec, Unit};

/// Breite einer Spalte des Rasters in Pixeln.
pub const COLUMN_W: f32 = 204.0;
/// Abstand zwischen Karten, waagerecht wie senkrecht.
pub const GAP: f32 = 10.0;
/// Innenabstand des Fensters.
pub const PAD: f32 = 14.0;
/// Innenabstand einer Karte.
pub const CARD_PAD: f32 = 10.0;
/// Höhe der Überschrift einer Karte samt Abstand darunter.
pub const TITLE_H: f32 = 22.0;
/// Abstand zwischen Bedienelementen in einer Karte.
pub const ITEM_GAP: f32 = 6.0;
/// Höhe der Fußzeile.
pub const FOOTER_H: f32 = 24.0;
/// Höhe der Hauptwahl ohne und mit Erklärung.
pub const CHOICE_H: f32 = 34.0;
/// Siehe [`CHOICE_H`].
pub const CHOICE_HINT_H: f32 = 46.0;
/// Breite und Höhe eines Reglers samt Wert und Name.
pub const KNOB_CELL: (f32, f32) = (72.0, KNOB_H);
/// Dasselbe für einen Hauptregler.
pub const MAIN_CELL: (f32, f32) = (84.0, KNOB_LARGE_H);
/// Höhe einer Wahl samt Name.
pub const FIELD_CELL_H: f32 = 47.0;
/// Höhe eines Schalters.
pub const SWITCH_H: f32 = 26.0;
/// Höhe der Absenkungsanzeige samt Karte.
pub const REDUCTION_H: f32 = 76.0;
/// Höhe der Kennlinien von Kompressor, Sättigung und Clipper samt Karte.
pub const CURVE_H: f32 = 152.0;
/// Höhe der Datei des Samplers samt Karte.
pub const SAMPLE_H: f32 = 156.0;
/// Höhe der Live Anzeige von Tune.
pub const TUNE_LIVE_H: f32 = 176.0;
/// Höhe der Karten mit Tonart und Klaviatur.
pub const TUNE_KEY_H: f32 = 142.0;

/// Platz eines Reglers in der einfachen Ansicht, so viele passen nebeneinander.
const STAR_W: f32 = 142.0;
const STARS: f32 = 4.0;
/// So viele Regler stehen in der einfachen Ansicht höchstens nebeneinander.
pub const ROW_KNOBS: usize = STARS as usize;
/// Innere Breite der einfachen Ansicht.
pub const SIMPLE_W: f32 = STARS * STAR_W;
/// Luft über und unter den Reglern der einfachen Ansicht.
pub const STAR_PAD: f32 = 20.0;
/// Höhe der flachen Zeile über den Reglern der einfachen Ansicht.
pub const SIMPLE_ROW_H: f32 = DROPDOWN_H;

/// Pixel je Zeichen einer Beschriftung und der Rand eines Segments, Schalters und einer Liste.
const CHAR_W: f32 = 7.0;
const SEGMENT_PAD: f32 = 14.0;
const SWITCH_PAD: f32 = 24.0;
const LIST_PAD: f32 = 44.0;
/// Breiter wird eine Wahl aus Segmenten nicht, sonst ist sie eine Liste.
const SEGMENTS_MAX: f32 = COLUMN_W - 2.0 * CARD_PAD;
/// Mehr Einträge passen nicht als große Umschalter nebeneinander.
const CHOICE_MAX: usize = 5;
/// Höher sollen die Karten eines Effekts ohne feste Breite nicht werden.
const CARDS_H: f32 = 300.0;

const OUTPUT: &str = "Ausgang";
const OTHERS: &str = "Weitere";
const ALL: &str = "Regler";
/// Regler, die ohne Beschreibung in die Karte "Ausgang" kommen.
const OUTPUT_NAMES: [&str; 6] = ["Ausgang", "Output", "Ausgleich", "Makeup", "Pegel", "Mix"];

/// Die drei Breiten eines Fensters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    /// Zwei Spalten.
    Small,
    /// Drei Spalten.
    Medium,
    /// Vier Spalten.
    Large,
}

impl Width {
    const ALL: [Self; 3] = [Self::Small, Self::Medium, Self::Large];

    /// Anzahl der Spalten.
    pub const fn columns(self) -> usize {
        match self {
            Self::Small => 2,
            Self::Medium => 3,
            Self::Large => 4,
        }
    }

    /// Breite des Fensters samt Rahmen in Pixeln.
    pub const fn window(self) -> f32 {
        span_w(self.columns()) + 2.0 * PAD + 2.0
    }
}

/// Breite von `columns` Spalten samt den Abständen dazwischen.
pub const fn span_w(columns: usize) -> f32 {
    columns as f32 * (COLUMN_W + GAP) - GAP
}

/// Was die Anzeigefläche oben zeigt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    /// Nichts, oder der Balken der Absenkung, wenn der Effekt eine meldet.
    Auto,
    /// Kennlinie des Kompressors mit der Absenkung.
    Compressor,
    /// Kennlinie der Sättigung.
    Saturation,
    /// Kennlinie des weichen Clippers mit der Absenkung.
    Clip,
    /// Note, Verlauf, Tonart und Klaviatur.
    Tune,
    /// Die Datei des Samplers, auch in der einfachen Ansicht.
    Sample,
}

/// Beschreibung eines Fensters. Alle Namen stehen so in der Reglertabelle.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Breite, `None` wählt die kleinste, die reicht.
    pub width: Option<Width>,
    /// Die wichtigste Wahl, sie steht als großer Umschalter oben.
    pub choice: Option<&'static str>,
    /// Erklärung je Eintrag der Hauptwahl, darf fehlen.
    pub hints: &'static [(&'static str, &'static str)],
    /// Die Anzeige oben.
    pub display: Display,
    /// Je Eintrag der Hauptwahl die Regler, die dann nichts bewirken. Sie sind blass, lassen sich
    /// aber stellen.
    pub idle: &'static [(&'static str, &'static [&'static str])],
    /// Hauptregler, sie sind größer und stehen in ihrer Karte vorn.
    pub main: &'static [&'static str],
    /// Karten mit Überschrift und Reglern. Ein Name nimmt auch Regler mit, die mit ihm und einem
    /// Leerzeichen beginnen ("Tiefen" auch "Tiefen Freq"), wenn keine Karte sie selbst nennt.
    pub groups: &'static [(&'static str, &'static [&'static str])],
    /// Jede Karte ist nur eine Spalte breit und bricht um, für viele gleiche Bänder.
    pub narrow: bool,
    /// Die einfache Ansicht. Ohne sie zeigt das Fenster immer alles.
    pub simple: Option<Simple>,
}

/// Beschreibung der einfachen Ansicht: eine flache Zeile mit der Hauptwahl, darunter wenige große
/// Regler. Sie ändert keinen Wert.
#[derive(Clone, Copy, Debug)]
pub struct Simple {
    /// Regler und wie sie dort heißen: bis zu [`ROW_KNOBS`] in einer Zeile, sechs in zweien.
    pub knobs: &'static [(&'static str, &'static str)],
    /// Hörbare Regler, die dort fehlen, leer heißt alle übrigen. Steht einer nicht auf seiner
    /// Vorgabe, trägt der Umschalter eine Marke.
    pub noted: &'static [&'static str],
    /// Eine zweite Wahl rechts neben der Hauptwahl.
    pub second: Option<&'static str>,
}

const PLAIN: Look = Look {
    width: None,
    choice: None,
    hints: &[],
    display: Display::Auto,
    idle: &[],
    main: &[],
    groups: &[],
    narrow: false,
    simple: None,
};

/// Eine einfache Ansicht, deren Marke auf jeden übrigen Regler hinweist.
const fn simple(knobs: &'static [(&'static str, &'static str)]) -> Option<Simple> {
    Some(Simple {
        knobs,
        noted: &[],
        second: None,
    })
}

/// Eine Beschreibung nur aus der einfachen Ansicht.
const fn plain(knobs: &'static [(&'static str, &'static str)]) -> Look {
    Look {
        simple: simple(knobs),
        ..PLAIN
    }
}

/// Die Beschreibungen, nach dem Kurznamen des Effekts.
const LOOKS: &[(&str, Look)] = &[
    (
        SAMPLER,
        Look {
            width: Some(Width::Large),
            choice: Some("Abspielen"),
            hints: &[
                ("One Shot", "Spielt immer bis zum Ende"),
                ("Gehalten", "Klingt, solange die Note dauert"),
                ("Loop", "Wiederholt den Bereich, solange die Note dauert"),
            ],
            display: Display::Sample,
            idle: &[
                ("One Shot", &["Release", "Loop Anfang", "Loop Blende"]),
                ("Gehalten", &["Loop Anfang", "Loop Blende"]),
            ],
            main: &["Grundton"],
            groups: &[
                ("Sample", &["Grundton", "Feinstimmung", "Anfang", "Ende"]),
                ("Loop", &["Loop Anfang", "Loop Blende"]),
                ("Hüllkurve", &["Attack", "Decay", "Sustain", "Release"]),
                ("Filter", &["Filtertyp", "Cutoff", "Resonanz"]),
                ("Spielweise", &["Stimmen", "Gleiten", "Dynamik"]),
                (OUTPUT, &["Drive", "Lautstärke"]),
            ],
            simple: Some(Simple {
                knobs: &[
                    ("Grundton", "Grundton"),
                    ("Gleiten", "Gleiten"),
                    ("Lautstärke", "Lautstärke"),
                    ("Cutoff", "Helligkeit"),
                    ("Drive", "Drive"),
                    ("Release", "Ausklang"),
                ],
                noted: &["Feinstimmung", "Attack", "Sustain", "Filtertyp", "Resonanz"],
                second: Some("Stimmen"),
            }),
            ..PLAIN
        },
    ),
    (
        SYNTH,
        Look {
            width: Some(Width::Large),
            choice: Some("Osz 1"),
            main: &["Cutoff"],
            groups: &[
                (
                    "Oszillator 2",
                    &["Osz 2", "Mischung", "Halbtöne", "Verstimmung", "Pulsbreite"],
                ),
                ("Filter", &["Filtertyp", "Cutoff", "Resonanz", "Hüllkurve"]),
                (
                    "Hüllkurve Lautstärke",
                    &["Attack", "Decay", "Sustain", "Release"],
                ),
                (
                    "Hüllkurve Filter",
                    &["F Attack", "F Decay", "F Sustain", "F Release"],
                ),
                (
                    "LFO",
                    &["LFO Form", "LFO Tempo", "LFO Tonhöhe", "LFO Filter"],
                ),
                ("Spielweise", &["Stimmen", "Gleiten", "Dynamik"]),
                ("Charakter", &["Punch", "Punch Zeit", "Drive"]),
                (OUTPUT, &["Breite", "Lautstärke"]),
            ],
            simple: Some(Simple {
                knobs: &[
                    ("Cutoff", "Helligkeit"),
                    ("Breite", "Breite"),
                    ("Lautstärke", "Lautstärke"),
                    ("Attack", "Anschlag"),
                    ("Decay", "Abklingen"),
                    ("Release", "Ausklang"),
                ],
                noted: &["Punch", "Drive", "Gleiten", "LFO Tonhöhe", "LFO Filter"],
                second: Some("Stimmen"),
            }),
            ..PLAIN
        },
    ),
    (
        "Tune",
        Look {
            width: Some(Width::Large),
            choice: Some("Modus"),
            hints: &[
                ("Natürlich", "Sanft, Vibrato und Ausdruck bleiben"),
                ("Hart", "Jede Note rastet sofort ein"),
            ],
            display: Display::Tune,
            idle: &[(
                "Hart",
                &[
                    "Tempo",
                    "Flex",
                    "Übergang",
                    "Toleranz",
                    "Natürlich",
                    "Vibrato",
                ],
            )],
            main: &["Tempo"],
            groups: &[
                (
                    "Korrektur",
                    &["Tempo", "Flex", "Übergang", "Toleranz", "Natürlich"],
                ),
                (
                    "Vibrato",
                    &["Vibrato", "Vib. Tiefe", "Vib. Rate", "Vib. Start"],
                ),
                (
                    "Stimme",
                    &["Formant", "Transponieren", "Feinstimmung", "Stimmlage"],
                ),
                (OUTPUT, &["Mix"]),
            ],
            simple: Some(Simple {
                knobs: &[
                    ("Tempo", "Tempo"),
                    ("Flex", "Flex"),
                    ("Natürlich", "Humanize"),
                    ("Vibrato", "Vibrato"),
                ],
                noted: &[
                    "Transponieren",
                    "Formant",
                    "Vib. Tiefe",
                    "Feinstimmung",
                    "Mix",
                ],
                second: None,
            }),
            narrow: false,
        },
    ),
    (
        "Comp",
        Look {
            width: Some(Width::Medium),
            display: Display::Compressor,
            main: &["Schwelle", "Ratio"],
            groups: &[
                ("Kompressor", &["Schwelle", "Ratio", "Knie"]),
                ("Zeit", &["Attack", "Release", "Auto Release"]),
                ("Erkennung", &["Hochpass", "Link", "Detektor"]),
                (OUTPUT, &["Makeup", "Mix", "Auto Makeup"]),
            ],
            simple: simple(&[
                ("Schwelle", "Schwelle"),
                ("Ratio", "Ratio"),
                ("Release", "Release"),
                ("Makeup", "Makeup"),
            ]),
            ..PLAIN
        },
    ),
    (
        "Sat",
        Look {
            choice: Some("Kennlinie"),
            display: Display::Saturation,
            main: &["Drive"],
            ..PLAIN
        },
    ),
    (
        "Soft Clip",
        Look {
            width: Some(Width::Small),
            display: Display::Clip,
            main: &["Eingang", "Schwelle", "Ausgang"],
            groups: &[
                ("Clipper", &["Eingang", "Schwelle"]),
                (OUTPUT, &["Ausgang"]),
            ],
            ..PLAIN
        },
    ),
    (
        "Vintage",
        Look {
            width: Some(Width::Medium),
            choice: Some("Bauart"),
            main: &["Schwelle"],
            groups: &[
                (
                    "Kompressor",
                    &["Schwelle", "Attack", "Release", "Farbe", "Ratio"],
                ),
                (OUTPUT, &["Ausgleich", "Mix"]),
            ],
            simple: simple(&[
                ("Schwelle", "Schwelle"),
                ("Attack", "Attack"),
                ("Release", "Release"),
                ("Ausgleich", "Ausgleich"),
            ]),
            ..PLAIN
        },
    ),
    (
        "Pre 73",
        Look {
            width: Some(Width::Medium),
            main: &["Drive"],
            groups: &[
                ("Tiefen", &["Tiefen", "Tiefen Freq"]),
                ("Mitten", &["Mitten", "Mitten Freq"]),
                ("Höhen", &["Höhen"]),
                ("Vorverstärker", &["Drive", "Hochpass"]),
                (OUTPUT, &["Ausgang"]),
            ],
            simple: simple(&[
                ("Drive", "Drive"),
                ("Tiefen", "Tiefen"),
                ("Mitten", "Mitten"),
                ("Höhen", "Höhen"),
            ]),
            ..PLAIN
        },
    ),
    (
        "Kanal E",
        Look {
            width: Some(Width::Large),
            groups: &[
                ("Tiefen", &["Tiefen"]),
                ("Mitten 1", &["Mitten 1"]),
                ("Mitten 2", &["Mitten 2"]),
                ("Höhen", &["Höhen"]),
                ("Filter", &["Hochpass", "Tiefpass"]),
                (
                    "Gate und Kompressor",
                    &["Gate", "Schwelle", "Ratio", "Release"],
                ),
                (OUTPUT, &["Ausgang"]),
            ],
            simple: simple(&[
                ("Tiefen", "Tiefen"),
                ("Mitten 2", "Mitten"),
                ("Höhen", "Höhen"),
                ("Schwelle", "Kompressor"),
            ]),
            ..PLAIN
        },
    ),
    (
        "P1 EQ",
        Look {
            width: Some(Width::Large),
            groups: &[
                ("Tiefen", &["Tiefen"]),
                ("Höhen", &["Höhen +", "Breite", "Höhen Freq"]),
                ("Höhen senken", &["Höhen -", "Senk. Freq"]),
                (OUTPUT, &["Röhre", "Ausgang"]),
            ],
            simple: simple(&[
                ("Tiefen +", "Tiefen"),
                ("Höhen +", "Höhen"),
                ("Röhre", "Röhre"),
                ("Ausgang", "Ausgang"),
            ]),
            ..PLAIN
        },
    ),
    (
        "Dyn EQ",
        Look {
            width: Some(Width::Large),
            groups: &[
                ("Band 1", &["1"]),
                ("Band 2", &["2"]),
                ("Band 3", &["3"]),
                ("Band 4", &["4"]),
                ("Zeit", &["Attack", "Release"]),
                (OUTPUT, &["Output"]),
            ],
            simple: simple(&[
                ("1 Bereich", "Band 1"),
                ("2 Bereich", "Band 2"),
                ("3 Bereich", "Band 3"),
                ("4 Bereich", "Band 4"),
            ]),
            ..PLAIN
        },
    ),
    (
        "Multi 4",
        Look {
            width: Some(Width::Large),
            groups: &[
                ("Band 1", &["1"]),
                ("Band 2", &["2"]),
                ("Band 3", &["3"]),
                ("Band 4", &["4"]),
                ("Trennung", &["Trenn 1", "Trenn 2", "Trenn 3"]),
                ("Kompressor", &["Ratio", "Tempo"]),
                (OUTPUT, &["Mix"]),
            ],
            simple: simple(&[
                ("1 Schwelle", "Band 1"),
                ("2 Schwelle", "Band 2"),
                ("3 Schwelle", "Band 3"),
                ("4 Schwelle", "Band 4"),
            ]),
            ..PLAIN
        },
    ),
    (
        "Lin EQ",
        Look {
            width: Some(Width::Medium),
            groups: &[
                ("Tiefen", &["Tiefen"]),
                ("Höhen", &["Höhen"]),
                ("Filter", &["Hochpass", "Tiefpass"]),
                ("Mitten 1", &["Mitten 1"]),
                ("Mitten 2", &["Mitten 2"]),
                ("Mitten 3", &["Mitten 3"]),
            ],
            narrow: true,
            simple: simple(&[
                ("Tiefen", "Tiefen"),
                ("Mitten 1", "Tiefmitten"),
                ("Mitten 3", "Hochmitten"),
                ("Höhen", "Höhen"),
            ]),
            ..PLAIN
        },
    ),
    (
        "Gate",
        plain(&[
            ("Schwelle", "Schwelle"),
            ("Tiefe", "Tiefe"),
            ("Hold", "Hold"),
            ("Release", "Release"),
        ]),
    ),
    (
        "DeEss",
        plain(&[
            ("Freq", "Frequenz"),
            ("Schwelle", "Schwelle"),
            ("Ratio", "Ratio"),
        ]),
    ),
    (
        "Chorus",
        plain(&[
            ("Rate", "Rate"),
            ("Tiefe", "Tiefe"),
            ("Breite", "Breite"),
            ("Mix", "Mix"),
        ]),
    ),
    (
        "Phaser",
        plain(&[
            ("Rate", "Rate"),
            ("Tiefe", "Tiefe"),
            ("Feedback", "Feedback"),
            ("Mix", "Mix"),
        ]),
    ),
    (
        "Doubler",
        plain(&[
            ("Verstimmung", "Verstimmung"),
            ("Verzögerung", "Verzögerung"),
            ("Breite", "Breite"),
            ("Pegel", "Pegel"),
        ]),
    ),
    (
        "Vocoder",
        plain(&[
            ("Zischlaute", "Zischlaute"),
            ("Breite", "Breite"),
            ("Pegel", "Pegel"),
            ("Mix", "Mix"),
        ]),
    ),
    (
        "Band",
        plain(&[
            ("Eingang", "Eingang"),
            ("Vormagn.", "Vormagnetisierung"),
            ("Wow", "Wow"),
            ("Ausgang", "Ausgang"),
        ]),
    ),
    (
        "Amp",
        plain(&[
            ("Gain", "Gain"),
            ("Bass", "Bass"),
            ("Mitten", "Mitten"),
            ("Höhen", "Höhen"),
        ]),
    ),
    (
        "Filter",
        plain(&[
            ("Frequenz", "Frequenz"),
            ("Resonanz", "Resonanz"),
            ("LFO Tiefe", "LFO"),
            ("Hüllkurve", "Hüllkurve"),
        ]),
    ),
    (
        "Bandecho",
        plain(&[
            ("Zeit", "Zeit"),
            ("Feedback", "Feedback"),
            ("Sättigung", "Sättigung"),
            ("Mix", "Mix"),
        ]),
    ),
    (
        "Raum",
        plain(&[
            ("Größe", "Größe"),
            ("Länge", "Länge"),
            ("Dämpfung", "Dämpfung"),
            ("Mix", "Mix"),
        ]),
    ),
    (
        "Frische",
        plain(&[
            ("Bass", "Bass"),
            ("Mitten", "Mitten"),
            ("Präsenz", "Präsenz"),
            ("Luft", "Luft"),
        ]),
    ),
];

/// Regler, deren Einheit die Tabelle der Engine nicht nennt.
const CENT_NAMES: [&str; 4] = ["Toleranz", "Vib. Tiefe", "Feinstimmung", "Cent"];
const SEMITONE_NAMES: [&str; 3] = ["Formant", "Transponieren", "Halbtöne"];

/// In welcher Reihenfolge eine Liste die `count` Einträge der Wahl `name` zeigt. Projekte speichern
/// ihre Nummern, deshalb stehen sie bei der Stimmlage von Tune nicht nach der Höhe.
pub fn shown_order(name: &str, count: usize) -> Vec<usize> {
    match (name, count) {
        ("Stimmlage", 5) => vec![1, 0, 3, 4, 2],
        _ => (0..count).collect(),
    }
}

/// Bereich und Darstellung des Reglers `name`, mit Einheit, wenn nur die Tabelle keine nennt.
pub fn shown_spec(name: &str, spec: KnobSpec) -> KnobSpec {
    let unit = match spec.unit {
        Unit::None if CENT_NAMES.contains(&name) => Unit::Cent,
        Unit::None if name == "Vibrato" && spec.min < 0.0 => Unit::Steps,
        Unit::None if SEMITONE_NAMES.contains(&name) => Unit::Semitones,
        unit => unit,
    };
    KnobSpec { unit, ..spec }
}

/// Beschriftung des Reglers `name` in der Karte `title`. Was die Karte schon sagt, fällt weg, aus
/// "Mitten 1 Fq" wird in "Mitten 1" also "Freq". Der Name selbst bleibt, er steht in den Presets.
fn short_name(title: &str, name: &'static str) -> &'static str {
    let rest = match name.split_once(' ') {
        // "1 Gain" in "Band 1".
        Some((band, rest)) if title.strip_prefix("Band ") == Some(band) => rest,
        // Bei Bändern heißt der Gain wie das Band.
        _ if name == title && !matches!(title, OUTPUT | "Vibrato") => "Gain",
        _ => name
            .strip_prefix(title)
            .and_then(|rest| rest.strip_prefix(' '))
            .unwrap_or(name),
    };
    match rest {
        "Höhen -" => "Absenken",
        "Senk. Freq" => "Freq",
        "F Attack" => "Attack",
        "F Decay" => "Decay",
        "F Sustain" => "Sustain",
        "F Release" => "Release",
        "+" => "Anheben",
        "-" => "Absenken",
        "Fq" => "Freq",
        "Output" => OUTPUT,
        _ => rest,
    }
}

/// Wie eine Wahl aussieht, mit ihrer Breite in Pixeln.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    /// Alle Einträge nebeneinander, jeder so breit wie die längste Beschriftung.
    Segments(f32),
    /// Eine aufklappende Liste, weil die Segmente nicht in eine Spalte passen.
    List(f32),
}

impl Field {
    /// Das Feld für die Beschriftungen.
    pub fn of(labels: &[&str]) -> Self {
        let text = labels.iter().map(|l| text_w(l)).fold(CHAR_W, f32::max);
        let width = (text + SEGMENT_PAD) * labels.len() as f32;
        if width <= SEGMENTS_MAX {
            Self::Segments(width)
        } else {
            Self::List((text + LIST_PAD).min(SEGMENTS_MAX))
        }
    }

    /// Breite in Pixeln.
    pub fn width(self) -> f32 {
        match self {
            Self::Segments(w) | Self::List(w) => w,
        }
    }
}

fn text_w(text: &str) -> f32 {
    text.chars().count() as f32 * CHAR_W
}

/// Art eines Bedienelements in einer Karte.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// Hauptregler.
    Main,
    /// Regler.
    Knob,
    /// Wahl.
    Choice(Field),
    /// Schalter.
    Switch,
}

/// Ein Bedienelement mit seinem Index in der Tabelle und seiner Größe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item {
    /// Index des Reglers in der Engine.
    pub index: usize,
    /// Beschriftung in seiner Karte.
    pub label: &'static str,
    /// Wie er bedient wird.
    pub shape: Shape,
    /// Breite und Höhe in Pixeln.
    pub size: (f32, f32),
}

/// Eine Karte.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// Überschrift.
    pub title: &'static str,
    /// Spalten, die sie einnimmt.
    pub span: usize,
    /// Bedienelemente je Zeile.
    pub lines: Vec<Vec<Item>>,
    /// Höhe der ersten Zeile, in allen Karten nebeneinander gleich.
    pub first: f32,
}

impl Card {
    /// Höhe der Zeile `at`.
    pub fn line_height(&self, at: usize) -> f32 {
        match at {
            0 => self.first,
            _ => self.lines.get(at).map_or(0.0, |line| line_h(line)),
        }
    }

    /// Höhe des Inhalts samt Rand und Überschrift.
    fn height(&self) -> f32 {
        let lines = (0..self.lines.len()).map(|at| self.line_height(at));
        let gaps = ITEM_GAP * self.lines.len().saturating_sub(1) as f32;
        lines.sum::<f32>() + gaps + TITLE_H + 2.0 * CARD_PAD + 2.0
    }
}

/// Höhe des höchsten Elements einer Zeile.
fn line_h(line: &[Item]) -> f32 {
    line.iter().map(|i| i.size.1).fold(0.0, f32::max)
}

/// Der Aufbau der einfachen Ansicht.
#[derive(Clone, Debug, PartialEq)]
pub struct SimplePlan {
    /// Index und Beschriftung der Regler, von links nach rechts.
    pub knobs: Vec<(usize, &'static str)>,
    /// Index, Name und Vorgabe der Regler, auf die die Marke hinweist.
    noted: Vec<(usize, &'static str, f32)>,
    /// Ob über den Reglern eine flache Zeile steht.
    pub head: bool,
    /// Ob darunter eine zweite für das Ziel von Tune steht.
    pub goal: bool,
    /// Ob dazwischen der Balken der Absenkung steht.
    pub reduction: bool,
    /// Die zweite Wahl neben der Hauptwahl.
    pub second: Option<usize>,
    /// Ob dazwischen die Datei des Samplers steht.
    pub sample: bool,
}

impl SimplePlan {
    /// `None`, wenn es keinen der Regler gibt. `head` ist die Hauptwahl, `reduction` zeigt den
    /// Balken der Absenkung.
    fn new(look: &Look, params: &[FxParam], head: Option<usize>, reduction: bool) -> Option<Self> {
        let simple = look.simple?;
        let find = |name: &str| params.iter().position(|p| p.name == name);
        let knobs: Vec<_> = simple
            .knobs
            .iter()
            .filter_map(|(name, label)| Some((find(name)?, *label)))
            .collect();
        let second = simple.second.and_then(find);
        let shown =
            |i: usize| Some(i) == head || Some(i) == second || knobs.iter().any(|(k, _)| *k == i);
        let noted = params.iter().enumerate().filter(|(i, param)| {
            simple.noted.contains(&param.name) || simple.noted.is_empty() && !shown(*i)
        });
        let noted = noted.map(|(i, param)| (i, param.name, param.default_value()));
        let noted = noted.collect();
        (!knobs.is_empty()).then_some(Self {
            knobs,
            noted,
            head: head.is_some(),
            goal: look.display == Display::Tune,
            reduction,
            second,
            sample: look.display == Display::Sample,
        })
    }

    /// Hörbare Regler, die nicht auf ihrer Vorgabe stehen und in dieser Ansicht fehlen.
    pub fn noted(&self, values: &[f32]) -> Vec<&'static str> {
        let changed = |(index, _, default): &&(usize, &str, f32)| {
            values.get(*index).is_some_and(|value| value != default)
        };
        let noted = self.noted.iter().filter(changed);
        noted.map(|(_, name, _)| *name).collect()
    }

    /// Die Regler je Zeile. Was nicht in eine passt, verteilt sich gleichmäßig auf zwei.
    pub fn knob_rows(&self) -> impl Iterator<Item = &[(usize, &'static str)]> {
        let count = self.knobs.len();
        let per_row = if count > ROW_KNOBS {
            count.div_ceil(2)
        } else {
            count
        };
        self.knobs.chunks(per_row.max(1))
    }

    /// Breite und Höhe des Fensters.
    pub fn size(&self) -> (f32, f32) {
        let width = STARS * STAR_W + 2.0 * PAD + 2.0;
        let part = |on: bool, height: f32| if on { height + GAP } else { 0.0 };
        let head = part(self.head, SIMPLE_ROW_H) + part(self.goal, SIMPLE_ROW_H);
        let top = head + part(self.reduction, REDUCTION_H) + part(self.sample, SAMPLE_H);
        let rows = self.knob_rows().count() as f32;
        let knobs = rows * (KNOB_STAR_H + STAR_PAD) + STAR_PAD;
        let content = top + knobs + GAP;
        let height = EFFECT_TITLE_H + 2.0 * PAD + content + FOOTER_H + 2.0;
        (width, height)
    }
}

/// Der fertige Aufbau eines Fensters.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// Breite des Fensters.
    pub width: Width,
    /// Hauptwahl: Index des Reglers.
    pub choice: Option<usize>,
    /// Erklärung je Eintrag der Hauptwahl.
    pub hints: &'static [(&'static str, &'static str)],
    /// Je Eintrag der Hauptwahl die Regler, die dann nichts bewirken.
    idle: Vec<(usize, Vec<usize>)>,
    /// Die Anzeige oben.
    pub display: Display,
    /// Karten je Zeile mit der Höhe der Zeile.
    pub rows: Vec<(f32, Vec<Card>)>,
    /// Die einfache Ansicht, wenn der Effekt eine hat.
    pub simple: Option<SimplePlan>,
    reduction: bool,
}

impl Plan {
    /// Der Aufbau für die Art, auch ohne eigene Beschreibung.
    pub fn of(kind: FxKind) -> Self {
        let look = LOOKS
            .iter()
            .find(|(name, _)| match kind {
                FxKind::Synth => *name == SYNTH,
                FxKind::Sampler => *name == SAMPLER,
                _ => FxKind::from_name(name) == Some(kind),
            })
            .map_or(PLAIN, |(_, look)| *look);
        let params: Vec<FxParam> = (0..kind.param_count())
            .filter_map(|i| kind.param(i))
            .collect();
        Self::new(&look, &params, kind.reduction_range().is_some())
    }

    /// Der Aufbau nach `look` für die Regler `params`.
    pub fn new(look: &Look, params: &[FxParam], reduction: bool) -> Self {
        let choice = look
            .choice
            .and_then(|name| params.iter().position(|p| p.name == name))
            .filter(|&i| {
                let labels = params.get(i).map(|p| labels(p).len());
                labels.is_some_and(|n| (1..=CHOICE_MAX).contains(&n))
            });
        // Die Ansicht von Tune bedient Tonart und Noten selbst.
        let own = (look.display == Display::Tune).then(|| TuneMap::new(params.to_vec()));
        let groups = groups(look, params, |i| {
            Some(i) == choice || own.as_ref().is_some_and(|map| map.claims(i))
        });
        let entries = choice.and_then(|i| params.get(i)).map_or(&[][..], labels);
        let idle: Vec<(usize, Vec<usize>)> = look
            .idle
            .iter()
            .filter_map(|(entry, names)| {
                let at = entries.iter().position(|l| l == entry)?;
                let hit = |i: &usize| params.get(*i).is_some_and(|p| names.contains(&p.name));
                Some((at, (0..params.len()).filter(hit).collect()))
            })
            .collect();
        let simple = SimplePlan::new(look, params, choice, reduction);
        let build = |width: Width| {
            let columns = width.columns();
            let cards = groups.iter().map(|(title, members)| {
                let items = items(look, params, title, members);
                let span = if look.narrow {
                    1
                } else {
                    span_of(&items, columns)
                };
                (*title, span, items)
            });
            Self {
                width,
                choice,
                hints: look.hints,
                idle: idle.clone(),
                display: look.display,
                rows: arrange(cards.collect(), columns),
                simple: simple.clone(),
                reduction,
            }
        };
        match look.width {
            Some(width) => build(width),
            // Neben dem Umschalter braucht der Titel mehr Platz als das schmale Fenster hat.
            None => Width::ALL
                .into_iter()
                .filter(|&width| simple.is_none() || width != Width::Small)
                .map(build)
                .find(|plan| plan.cards_height() <= CARDS_H)
                .unwrap_or_else(|| build(Width::Large)),
        }
    }

    /// Das Bedienelement des Reglers `index`, wenn es in einer Karte steht.
    pub fn item(&self, index: usize) -> Option<&Item> {
        let cards = self.rows.iter().flat_map(|(_, cards)| cards);
        let mut items = cards.flat_map(|card| card.lines.iter().flatten());
        items.find(|item| item.index == index)
    }

    /// Ob der Regler `index` beim Eintrag `chosen` der Hauptwahl nichts bewirkt.
    pub fn is_idle(&self, index: usize, chosen: usize) -> bool {
        let mut idle = self.idle.iter();
        idle.any(|(at, members)| *at == chosen && members.contains(&index))
    }

    /// Höhe der Hauptwahl, 0 ohne.
    pub fn choice_height(&self) -> f32 {
        match (self.choice, self.hints.is_empty()) {
            (None, _) => 0.0,
            (Some(_), true) => CHOICE_H,
            (Some(_), false) => CHOICE_HINT_H,
        }
    }

    fn display_height(&self) -> f32 {
        match self.display {
            Display::Auto if self.reduction => REDUCTION_H,
            Display::Auto => 0.0,
            Display::Compressor | Display::Saturation | Display::Clip => CURVE_H,
            Display::Tune => TUNE_LIVE_H + GAP + TUNE_KEY_H,
            Display::Sample => SAMPLE_H,
        }
    }

    fn cards_height(&self) -> f32 {
        let gaps = GAP * self.rows.len().saturating_sub(1) as f32;
        self.rows.iter().map(|(h, _)| h).sum::<f32>() + gaps
    }

    /// Breite und Höhe des ganzen Fensters.
    pub fn size(&self) -> (f32, f32) {
        let parts = [
            self.choice_height(),
            self.display_height(),
            self.cards_height(),
        ];
        let content: f32 = parts.iter().filter(|&&h| h > 0.0).map(|h| h + GAP).sum();
        let height = EFFECT_TITLE_H + 2.0 * PAD + content + FOOTER_H + 2.0;
        (self.width.window(), height)
    }
}

fn labels(param: &FxParam) -> &'static [&'static str] {
    match param.control {
        Control::Choice { labels, .. } => labels,
        _ => &[],
    }
}

/// Die Regler je Karte in ihrer Reihenfolge, "Ausgang" zuletzt. `taken` sind schon vergebene.
fn groups(
    look: &Look,
    params: &[FxParam],
    taken: impl Fn(usize) -> bool,
) -> Vec<(&'static str, Vec<usize>)> {
    let mut rest: Vec<usize> = (0..params.len()).filter(|&i| !taken(i)).collect();
    let name = |i: usize| params.get(i).map_or("", |p| p.name);
    if look.groups.is_empty() {
        let (output, main): (Vec<_>, Vec<_>) = rest
            .into_iter()
            .partition(|&i| OUTPUT_NAMES.contains(&name(i)));
        return [(ALL, main), (OUTPUT, output)]
            .into_iter()
            .filter(|(_, members)| !members.is_empty())
            .collect();
    }
    let named = |i: usize| {
        look.groups
            .iter()
            .any(|(_, names)| names.contains(&name(i)))
    };
    let mut out: Vec<(&'static str, Vec<usize>)> = Vec::new();
    for (title, names) in look.groups {
        let mut members = Vec::new();
        for wanted in *names {
            rest.retain(|&i| {
                let longer = name(i).strip_prefix(wanted);
                let hit =
                    longer == Some("") || longer.is_some_and(|l| l.starts_with(' ')) && !named(i);
                if hit {
                    members.push(i);
                }
                !hit
            });
        }
        out.push((title, members));
    }
    out.push((OTHERS, rest));
    out.retain(|(_, members)| !members.is_empty());
    out.sort_by_key(|(title, _)| *title == OUTPUT);
    out
}

/// Die Bedienelemente einer Karte: Hauptregler, Regler, Wahlen, Schalter.
fn items(look: &Look, params: &[FxParam], title: &str, members: &[usize]) -> Vec<Item> {
    let mut items: Vec<Item> = members
        .iter()
        .filter_map(|&index| {
            let param = params.get(index)?;
            let label = short_name(title, param.name);
            let (shape, size) = match param.control {
                Control::Knob(_) if look.main.contains(&param.name) => (Shape::Main, MAIN_CELL),
                Control::Knob(_) => (Shape::Knob, KNOB_CELL),
                Control::Choice { labels, .. } => {
                    let field = Field::of(labels);
                    let width = field.width().max(text_w(label));
                    (Shape::Choice(field), (width, FIELD_CELL_H))
                }
                Control::Toggle { .. } => {
                    (Shape::Switch, (text_w(param.name) + SWITCH_PAD, SWITCH_H))
                }
            };
            Some(Item {
                index,
                label,
                shape,
                size,
            })
        })
        .collect();
    items.sort_by_key(|item| match item.shape {
        Shape::Main => 0,
        Shape::Knob => 1,
        Shape::Choice(_) => 2,
        Shape::Switch => 3,
    });
    items
}

/// Breite der Elemente nebeneinander.
fn line_w(items: impl Iterator<Item = Item>) -> f32 {
    items.map(|i| i.size.0 + ITEM_GAP).sum::<f32>() - ITEM_GAP
}

/// Platz für den Inhalt einer Karte über `span` Spalten.
fn room(span: usize) -> f32 {
    span_w(span) - 2.0 * CARD_PAD - 2.0
}

/// So viele Spalten braucht die Karte, damit ihre Drehregler in eine Zeile passen.
fn span_of(items: &[Item], columns: usize) -> usize {
    let knobs = items
        .iter()
        .copied()
        .filter(|i| matches!(i.shape, Shape::Main | Shape::Knob));
    let width = line_w(knobs);
    (1..columns).find(|&s| width <= room(s)).unwrap_or(columns)
}

/// Bricht die Elemente so um, dass jede Zeile in die Karte passt.
fn wrap(items: Vec<Item>, span: usize) -> Vec<Vec<Item>> {
    let mut lines: Vec<Vec<Item>> = Vec::new();
    for item in items {
        match lines.last_mut() {
            Some(line) if line_w(line.iter().copied().chain([item])) <= room(span) => {
                line.push(item);
            }
            _ => lines.push(vec![item]),
        }
    }
    lines
}

/// Macht Regler und Wahlen einer Zeile gleich hoch, damit ihre Mitten und Namen fluchten.
fn level(line: &mut [Item], height: f32) {
    for item in line.iter_mut().filter(|i| i.shape != Shape::Switch) {
        item.size.1 = height;
    }
}

/// Verteilt die Karten auf Zeilen, jede füllt alle Spalten. Die letzte Karte steht unten rechts
/// und nie allein, wenn eine andere neben sie passt.
fn arrange(cards: Vec<(&'static str, usize, Vec<Item>)>, columns: usize) -> Vec<(f32, Vec<Card>)> {
    let mut rows: Vec<Vec<(&'static str, usize, Vec<Item>)>> = Vec::new();
    let used = |row: &[(&'static str, usize, Vec<Item>)]| row.iter().map(|c| c.1).sum::<usize>();
    for card in cards {
        match rows.last_mut() {
            Some(row) if used(row) + card.1 <= columns => row.push(card),
            _ => rows.push(vec![card]),
        }
    }
    if let [.., above, last] = rows.as_mut_slice()
        && last.len() == 1
        && above.len() > 1
        && above.last().is_some_and(|c| c.1 + used(last) <= columns)
        && let Some(card) = above.pop()
    {
        last.insert(0, card);
    }
    rows.into_iter()
        .map(|mut row| {
            // Was übrig bleibt, bekommt die vollste Karte, "Ausgang" nur, wenn sie allein steht.
            let spare = columns.saturating_sub(used(&row));
            let widest = row
                .iter_mut()
                .rev()
                .max_by_key(|c| (c.0 != OUTPUT, c.2.len()));
            if let Some(card) = widest {
                card.1 += spare;
            }
            let wrapped = row
                .into_iter()
                .map(|(title, span, items)| (title, span, wrap(items, span)));
            let mut wrapped: Vec<_> = wrapped.collect();
            let first = wrapped
                .iter()
                .filter_map(|(_, _, lines)| lines.first())
                .map(|line| line_h(line))
                .fold(0.0, f32::max);
            for (_, _, lines) in &mut wrapped {
                for (at, line) in lines.iter_mut().enumerate() {
                    let height = if at == 0 { first } else { line_h(line) };
                    level(line, height);
                }
            }
            let cards: Vec<Card> = wrapped
                .into_iter()
                .map(|(title, span, lines)| Card {
                    title,
                    span,
                    lines,
                    first,
                })
                .collect();
            let height = cards.iter().map(Card::height).fold(0.0, f32::max);
            (height, cards)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::inserts::EFFECTS;

    /// Alle Effekte außer dem EQ, der seine eigene Fläche hat.
    fn plans() -> impl Iterator<Item = (&'static str, FxKind, Plan)> {
        EFFECTS.iter().filter_map(|effect| {
            let kind = FxKind::from_name(effect.short).filter(|k| *k != FxKind::Eq)?;
            Some((effect.short, kind, Plan::of(kind)))
        })
    }

    fn cards(plan: &Plan) -> impl Iterator<Item = &Card> {
        plan.rows.iter().flat_map(|(_, row)| row)
    }

    fn titles(kind: &str) -> Vec<Vec<(&'static str, usize)>> {
        let plan = Plan::of(FxKind::from_name(kind).unwrap());
        let row = |(_, row): &(f32, Vec<Card>)| row.iter().map(|c| (c.title, c.span)).collect();
        plan.rows.iter().map(row).collect()
    }

    #[test]
    fn every_knob_of_every_effect_has_exactly_one_place() {
        for (name, kind, plan) in plans() {
            let own = (plan.display == Display::Tune).then(|| TuneMap::of(kind));
            for i in 0..kind.param_count() {
                let shown = cards(&plan)
                    .flat_map(|c| c.lines.iter().flatten())
                    .filter(|item| item.index == i)
                    .count();
                let elsewhere = plan.choice == Some(i) || own.as_ref().is_some_and(|m| m.claims(i));
                assert_eq!(shown + usize::from(elsewhere), 1, "{name} {i}");
            }
        }
    }

    #[test]
    fn every_window_fits_on_a_small_screen_and_fills_its_columns() {
        for (name, _, plan) in plans() {
            let height = plan.size().1;
            assert!(height <= 790.0, "{name}: {height}");
            assert!(plan.width.window() <= 880.0);
            for (_, row) in &plan.rows {
                let used: usize = row.iter().map(|c| c.span).sum();
                assert_eq!(used, plan.width.columns(), "{name}");
                for card in row {
                    for line in &card.lines {
                        let width = line_w(line.iter().copied());
                        assert!(width <= room(card.span), "{name} {}", card.title);
                    }
                }
            }
        }
    }

    #[test]
    fn the_output_is_always_at_the_bottom_right() {
        for (name, _, plan) in plans() {
            let last = cards(&plan).last().unwrap().title;
            let has = cards(&plan).any(|c| c.title == OUTPUT);
            assert!(!has || last == OUTPUT, "{name}");
        }
    }

    #[test]
    fn descriptions_name_only_knobs_that_exist() {
        for (name, look) in LOOKS {
            // Manche kommen erst.
            let Some(kind) = FxKind::from_name(name) else {
                continue;
            };
            let known = |n: &str| {
                (0..kind.param_count()).any(|i| kind.param(i).is_some_and(|p| p.name == n))
            };
            let named = look.groups.iter().flat_map(|(_, names)| *names);
            for n in named.chain(look.main).chain(&look.choice) {
                let band = (0..kind.param_count())
                    .filter_map(|i| kind.param(i))
                    .any(|p| p.name.split_once(' ').is_some_and(|(b, _)| b == *n));
                assert!(known(n) || band, "{name}: {n}");
            }
            let simple = look.simple.map_or(&[][..], |s| s.knobs);
            assert!(simple.len() <= 4);
            for (n, _) in simple {
                assert!(known(n), "{name}: {n}");
            }
        }
    }

    #[test]
    fn effects_with_more_than_six_knobs_have_a_simple_view() {
        for (name, kind, plan) in plans() {
            assert_eq!(plan.simple.is_some(), kind.param_count() > 6, "{name}");
            if let Some(simple) = &plan.simple {
                assert!(simple.size().1 < 400.0, "{name}");
                // Sonst verdrängt der Umschalter den Namen aus der Titelleiste.
                assert!(plan.width != Width::Small, "{name}");
            }
        }
    }

    #[test]
    fn without_a_list_the_mark_counts_every_hidden_knob() {
        use crate::fx_params::{choice, toggle};
        let look = Look {
            choice: Some("Art"),
            ..plain(&[("Mix", "Mix")])
        };
        let params = [
            choice("Art", &["Eins", "Zwei"], &[0.0, 1.0], 0),
            toggle("Mix", false),
            toggle("Tempo", false),
        ];
        let simple = Plan::new(&look, &params, false).simple.unwrap();
        assert_eq!(simple.noted(&[1.0, 1.0, 1.0]), ["Tempo"]);
        assert!(simple.head && !simple.reduction);
    }

    #[test]
    fn a_card_says_what_its_knobs_need_not_repeat() {
        for (title, name, want) in [
            ("Band 3", "3 Freq", "Freq"),
            ("Mitten 1", "Mitten 1 Fq", "Freq"),
            ("Mitten 1", "Mitten 1", "Gain"),
            ("Tiefen", "Tiefen +", "Anheben"),
            ("Höhen senken", "Höhen -", "Absenken"),
            ("Ausgang", "Ausgang", "Ausgang"),
            ("Vibrato", "Vibrato", "Vibrato"),
            ("Ausgang", "Output", "Ausgang"),
            ("Regler", "Tiefen Freq", "Tiefen Freq"),
        ] {
            assert_eq!(short_name(title, name), want, "{title} {name}");
        }
    }

    #[test]
    fn bands_have_a_card_each() {
        let band = |n| (["Band 1", "Band 2", "Band 3", "Band 4"][n], 2);
        assert_eq!(
            titles("Dyn EQ"),
            [
                vec![band(0), band(1)],
                vec![band(2), band(3)],
                vec![("Zeit", 3), (OUTPUT, 1)],
            ]
        );
        assert_eq!(titles("Multi 4")[0].len(), 4);
        assert_eq!(titles("Kanal E")[0].len(), 4);
    }

    #[test]
    fn described_effects_look_as_described() {
        assert_eq!(
            titles("Comp"),
            [
                vec![("Kompressor", 2), ("Zeit", 1)],
                vec![("Erkennung", 2), (OUTPUT, 1)],
            ]
        );
        assert_eq!(titles("Vintage"), [vec![("Kompressor", 2), (OUTPUT, 1)]]);
        assert_eq!(
            titles("Pre 73"),
            [
                vec![("Tiefen", 1), ("Mitten", 1), ("Höhen", 1)],
                vec![("Vorverstärker", 2), (OUTPUT, 1)],
            ]
        );
    }

    #[test]
    fn the_clipper_has_three_large_knobs_and_its_curve() {
        let plan = Plan::of(FxKind::from_name("Soft Clip").unwrap());
        assert_eq!(titles("Soft Clip"), [vec![("Clipper", 1), (OUTPUT, 1)]]);
        let order: Vec<_> = cards(&plan)
            .flat_map(|c| c.lines.iter().flatten())
            .collect();
        assert_eq!(order.iter().map(|i| i.index).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(plan.display_height(), CURVE_H);
        let mut items = cards(&plan).flat_map(|c| c.lines.iter().flatten());
        assert!(items.all(|i| i.shape == Shape::Main));
    }

    #[test]
    fn knobs_and_choices_side_by_side_have_the_same_height() {
        let plan = Plan::of(FxKind::from_name("Vintage").unwrap());
        let items = plan.rows[0].1.iter().flat_map(|c| &c.lines[0]);
        assert!(items.clone().any(|i| matches!(i.shape, Shape::Choice(_))));
        for item in items {
            assert_eq!(item.size.1, MAIN_CELL.1, "{item:?}");
        }
    }

    #[test]
    fn knobs_without_effect_are_idle_only_for_their_entry() {
        use crate::fx_params::{choice, toggle};
        let look = Look {
            choice: Some("Modus"),
            idle: &[("Hart", &["Tempo", "Fehlt"])],
            ..PLAIN
        };
        let params = [
            choice("Modus", &["Weich", "Hart"], &[0.0, 1.0], 0),
            toggle("Tempo", false),
            toggle("Mix", false),
        ];
        let plan = Plan::new(&look, &params, false);
        let idle = |chosen| [1, 2].map(|i| plan.is_idle(i, chosen));
        assert_eq!((idle(0), idle(1)), ([false, false], [true, false]));
    }

    #[test]
    fn the_simple_view_takes_its_knobs_by_name_and_notes_the_hidden_ones() {
        use crate::fx_params::toggle;
        let (_, look) = LOOKS.iter().find(|(name, _)| *name == "Tune").unwrap();
        let names = [
            "Mix",
            "Vibrato",
            "Natürlich",
            "Toleranz",
            "Flex",
            "Tempo",
            "Formant",
        ];
        let params = names.map(|name| toggle(name, false));
        let plan = Plan::new(look, &params, false);
        let simple = plan.simple.as_ref().unwrap();
        assert_eq!(
            simple.knobs,
            [(5, "Tempo"), (4, "Flex"), (2, "Humanize"), (1, "Vibrato")]
        );
        let mut values = [0.0; 7];
        assert!(simple.noted(&values).is_empty());
        (values[3], values[5]) = (1.0, 1.0);
        assert!(simple.noted(&values).is_empty(), "nicht genannt, sichtbar");
        (values[0], values[6]) = (1.0, 1.0);
        assert_eq!(simple.noted(&values), ["Mix", "Formant"]);
        let hart = look.idle.iter().find(|(mode, _)| *mode == "Hart").unwrap();
        for (name, _) in look.simple.unwrap().knobs {
            assert!(hart.1.contains(name), "{name} wirkt in Hart nicht");
        }
        let (small, full) = (simple.size(), plan.size());
        assert!(small.0 < full.0 && small.1 < 350.0 && small.1 < full.1);
        assert!(Plan::new(look, &[], false).simple.is_none());
        assert!(Plan::of(FxKind::Limiter).simple.is_none());
    }

    #[test]
    fn the_voices_are_listed_from_low_to_high() {
        let kind = FxKind::from_name("Tune").unwrap();
        let param = (0..kind.param_count()).filter_map(|i| kind.param(i));
        let param = param.into_iter().find(|p| p.name == "Stimmlage").unwrap();
        let labels = labels(&param);
        let shown = shown_order(param.name, labels.len());
        let shown: Vec<_> = shown.into_iter().map(|i| labels[i]).collect();
        assert_eq!(shown, ["Auto", "Bass", "Tenor", "Alt", "Sopran"]);
        assert_eq!(shown_order("Detektor", 3), [0, 1, 2]);
    }

    #[test]
    fn missing_units_come_from_the_name() {
        use crate::widgets::knob::Mapping;
        let spec = KnobSpec::new(0.0, 50.0, 8.0, Mapping::Linear, Unit::None);
        assert_eq!(shown_spec("Toleranz", spec).unit, Unit::Cent);
        assert_eq!(shown_spec("Formant", spec).unit, Unit::Semitones);
        assert_eq!(shown_spec("Vibrato", spec).unit, Unit::None);
        let around_zero = KnobSpec { min: -12.0, ..spec };
        assert_eq!(shown_spec("Vibrato", around_zero).unit, Unit::Steps);
        assert_eq!(shown_spec("Güte", spec).unit, Unit::None);
        let percent = KnobSpec::new(0.0, 1.0, 0.0, Mapping::Linear, Unit::Percent);
        assert_eq!(shown_spec("Formant", percent), percent);
    }

    #[test]
    fn an_effect_without_a_description_gets_knobs_and_output() {
        // Drei Regler brauchen beide Spalten, der Ausgang steht darunter.
        assert_eq!(titles("Pitch"), [vec![(ALL, 2)], vec![(OUTPUT, 2)]]);
    }

    #[test]
    fn a_name_takes_longer_names_along_and_the_rest_is_kept() {
        use crate::fx_params::toggle;
        let look = Look {
            groups: &[
                (OUTPUT, &["Mix"]),
                ("Eins", &["Vibrato"]),
                ("Zwei", &["Vibrato Tempo"]),
            ],
            ..PLAIN
        };
        let params =
            ["Mix", "Vibrato Tiefe", "Vibrato Tempo", "Vibratoart"].map(|name| toggle(name, false));
        let got = groups(&look, &params, |_| false);
        let want = [
            ("Eins", vec![1]),
            ("Zwei", vec![2]),
            (OTHERS, vec![3]),
            (OUTPUT, vec![0]),
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn choices_that_do_not_fit_become_a_list_that_shows_its_labels() {
        assert_eq!(Field::of(&["An", "Aus"]), Field::Segments(70.0));
        assert_eq!(
            Field::of(&["Chromatic", "Major", "Minor"]),
            Field::List(107.0)
        );
        for (name, kind, _) in plans() {
            for param in (0..kind.param_count()).filter_map(|i| kind.param(i)) {
                let all = labels(&param);
                if all.is_empty() {
                    continue;
                }
                let longest = all.iter().map(|l| l.chars().count()).max().unwrap() as f32;
                let room = match Field::of(all) {
                    Field::Segments(w) => w / all.len() as f32,
                    Field::List(w) => w - 34.0,
                };
                assert!(room >= longest * 6.5, "{name} {}", param.name);
            }
        }
    }
}
