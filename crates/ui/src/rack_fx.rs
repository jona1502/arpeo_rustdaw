//! Regler der Studio Effekte, wie das Effektfenster sie zeigt.
//!
//! Dieselbe Tabelle steht in `rustdaw_dsp::rack`, von dem die Oberfläche nichts wissen darf. Ein
//! Test in `app` (`insert_params`) vergleicht beide Regler für Regler. Der Name ist der Kurzname
//! aus [`crate::song::inserts::EFFECTS`] und steht im Projekt.

use crate::fx_params::{FxParam, choice, knob, toggle};
use crate::widgets::knob::{KnobSpec, Mapping, Unit};

/// Index des Effekts mit diesem Kurznamen.
pub(crate) fn index(name: &str) -> Option<u8> {
    let at = RACK.iter().position(|(n, _)| *n == name)?;
    u8::try_from(at).ok()
}

/// Kurzname zum Index.
pub fn name(index: u8) -> Option<&'static str> {
    RACK.get(usize::from(index)).map(|(name, _)| *name)
}

/// Die Regler zum Index, leer jenseits der Tabelle.
pub(crate) fn params(index: u8) -> &'static [FxParam] {
    RACK.get(usize::from(index))
        .map_or(&[], |(_, params)| *params)
}

/// Kurzname und Regler je Effekt.
const RACK: [(&str, &[FxParam]); 36] = [
    (
        "Pre 73",
        &[
            choice(
                "Hochpass",
                &["Aus", "50 Hz", "80 Hz", "160 Hz", "300 Hz"],
                &[0.0, 1.0, 2.0, 3.0, 4.0],
                0,
            ),
            choice(
                "Tiefen Freq",
                &["35 Hz", "60 Hz", "110 Hz", "220 Hz"],
                &[0.0, 1.0, 2.0, 3.0],
                1,
            ),
            knob(
                "Tiefen",
                KnobSpec::new(-16.0, 16.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            choice(
                "Mitten Freq",
                &[
                    "360 Hz", "700 Hz", "1,6 kHz", "3,2 kHz", "4,8 kHz", "7,2 kHz",
                ],
                &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
                2,
            ),
            knob(
                "Mitten",
                KnobSpec::new(-18.0, 18.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Höhen",
                KnobSpec::new(-16.0, 16.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Drive",
                KnobSpec::new(0.0, 1.0, 0.35, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Kanal E",
        &[
            knob(
                "Hochpass",
                KnobSpec::new(16.0, 400.0, 30.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Tiefpass",
                KnobSpec::new(2000.0, 22000.0, 22000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Gate",
                KnobSpec::new(-80.0, 0.0, -80.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Tiefen",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Tiefen Freq",
                KnobSpec::new(30.0, 450.0, 100.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Mitten 1",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mitten 1 Fq",
                KnobSpec::new(200.0, 2500.0, 500.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Mitten 2",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mitten 2 Fq",
                KnobSpec::new(600.0, 7000.0, 3000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Höhen",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Höhen Freq",
                KnobSpec::new(1500.0, 16000.0, 8000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Schwelle",
                KnobSpec::new(-48.0, 0.0, -18.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Ratio",
                KnobSpec::new(1.0, 20.0, 3.0, Mapping::Log, Unit::None),
            ),
            knob(
                "Release",
                KnobSpec::new(30.0, 2000.0, 150.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 2.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "P1 EQ",
        &[
            choice(
                "Tiefen Freq",
                &["20 Hz", "30 Hz", "60 Hz", "100 Hz"],
                &[0.0, 1.0, 2.0, 3.0],
                2,
            ),
            knob(
                "Tiefen +",
                KnobSpec::new(0.0, 14.0, 2.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Tiefen -",
                KnobSpec::new(0.0, 12.0, 1.0, Mapping::Linear, Unit::Db),
            ),
            choice(
                "Höhen Freq",
                &[
                    "3 kHz", "4 kHz", "5 kHz", "8 kHz", "10 kHz", "12 kHz", "16 kHz",
                ],
                &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0],
                5,
            ),
            knob(
                "Höhen +",
                KnobSpec::new(0.0, 16.0, 2.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Breite",
                KnobSpec::new(0.0, 1.0, 0.7, Mapping::Linear, Unit::Percent),
            ),
            choice(
                "Senk. Freq",
                &["5 kHz", "10 kHz", "20 kHz"],
                &[0.0, 1.0, 2.0],
                2,
            ),
            knob(
                "Höhen -",
                KnobSpec::new(0.0, 16.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Röhre",
                KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Dyn EQ",
        &[
            knob(
                "1 Freq",
                KnobSpec::new(20.0, 20000.0, 120.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "1 Q",
                KnobSpec::new(0.3, 10.0, 1.0, Mapping::Log, Unit::None),
            ),
            knob(
                "1 Gain",
                KnobSpec::new(-18.0, 18.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "1 Schwelle",
                KnobSpec::new(-60.0, 0.0, -24.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "1 Bereich",
                KnobSpec::new(-18.0, 18.0, -4.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "2 Freq",
                KnobSpec::new(20.0, 20000.0, 400.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "2 Q",
                KnobSpec::new(0.3, 10.0, 1.4, Mapping::Log, Unit::None),
            ),
            knob(
                "2 Gain",
                KnobSpec::new(-18.0, 18.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "2 Schwelle",
                KnobSpec::new(-60.0, 0.0, -24.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "2 Bereich",
                KnobSpec::new(-18.0, 18.0, -4.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "3 Freq",
                KnobSpec::new(20.0, 20000.0, 3000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "3 Q",
                KnobSpec::new(0.3, 10.0, 1.6, Mapping::Log, Unit::None),
            ),
            knob(
                "3 Gain",
                KnobSpec::new(-18.0, 18.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "3 Schwelle",
                KnobSpec::new(-60.0, 0.0, -30.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "3 Bereich",
                KnobSpec::new(-18.0, 18.0, -5.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "4 Freq",
                KnobSpec::new(20.0, 20000.0, 7500.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "4 Q",
                KnobSpec::new(0.3, 10.0, 1.4, Mapping::Log, Unit::None),
            ),
            knob(
                "4 Gain",
                KnobSpec::new(-18.0, 18.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "4 Schwelle",
                KnobSpec::new(-60.0, 0.0, -34.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "4 Bereich",
                KnobSpec::new(-18.0, 18.0, -6.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Attack",
                KnobSpec::new(1.0, 200.0, 8.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Release",
                KnobSpec::new(20.0, 1000.0, 150.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Output",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Vintage",
        &[
            choice(
                "Bauart",
                &["Opto", "FET", "Bus", "Röhre"],
                &[0.0, 1.0, 2.0, 3.0],
                2,
            ),
            knob(
                "Schwelle",
                KnobSpec::new(-48.0, 0.0, -20.0, Mapping::Linear, Unit::Db),
            ),
            choice(
                "Ratio",
                &["2:1", "4:1", "8:1", "12:1", "20:1", "Alle"],
                &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
                1,
            ),
            knob(
                "Attack",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Release",
                KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Farbe",
                KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausgleich",
                KnobSpec::new(-12.0, 24.0, 2.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "V Comp",
        &[
            knob(
                "Stärke",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Gate",
                KnobSpec::new(-80.0, -20.0, -55.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Output",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Rider",
        &[
            knob(
                "Ziel",
                KnobSpec::new(-40.0, -6.0, -20.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Hoch",
                KnobSpec::new(0.0, 12.0, 6.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Runter",
                KnobSpec::new(0.0, 12.0, 6.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Tempo",
                KnobSpec::new(0.25, 4.0, 1.0, Mapping::Log, Unit::None),
            ),
            knob(
                "Ruhe",
                KnobSpec::new(-70.0, -30.0, -50.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Output",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Multi 4",
        &[
            knob(
                "Trenn 1",
                KnobSpec::new(40.0, 500.0, 120.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Trenn 2",
                KnobSpec::new(300.0, 4000.0, 1000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Trenn 3",
                KnobSpec::new(2000.0, 16000.0, 5000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "1 Schwelle",
                KnobSpec::new(-60.0, 0.0, -20.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "2 Schwelle",
                KnobSpec::new(-60.0, 0.0, -20.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "3 Schwelle",
                KnobSpec::new(-60.0, 0.0, -22.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "4 Schwelle",
                KnobSpec::new(-60.0, 0.0, -26.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "1 Gain",
                KnobSpec::new(-12.0, 12.0, 2.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "2 Gain",
                KnobSpec::new(-12.0, 12.0, 2.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "3 Gain",
                KnobSpec::new(-12.0, 12.0, 2.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "4 Gain",
                KnobSpec::new(-12.0, 12.0, 2.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Ratio",
                KnobSpec::new(1.0, 20.0, 2.0, Mapping::Log, Unit::None),
            ),
            knob(
                "Tempo",
                KnobSpec::new(0.25, 4.0, 1.0, Mapping::Log, Unit::None),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "MV Lift",
        &[
            knob(
                "Leise",
                KnobSpec::new(0.0, 20.0, 6.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Laut",
                KnobSpec::new(0.0, 20.0, 5.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Output",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Maxi",
        &[
            knob(
                "Schwelle",
                KnobSpec::new(-24.0, 0.0, -3.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Obergrenze",
                KnobSpec::new(-12.0, 0.0, -1.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Release",
                KnobSpec::new(1.0, 1000.0, 80.0, Mapping::Log, Unit::Ms),
            ),
            toggle("Automatik", true),
            choice("Dither", &["Aus", "16 Bit", "24 Bit"], &[0.0, 1.0, 2.0], 0),
        ],
    ),
    (
        "Trans",
        &[
            knob(
                "Anschlag",
                KnobSpec::new(-1.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausklang",
                KnobSpec::new(-1.0, 1.0, 0.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Tempo",
                KnobSpec::new(0.25, 4.0, 1.0, Mapping::Log, Unit::None),
            ),
            toggle("Schutz", true),
            knob(
                "Output",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "NS Eins",
        &[
            knob(
                "Stärke",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Output",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "X Brumm",
        &[
            choice("Netz", &["50 Hz", "60 Hz"], &[0.0, 1.0], 0),
            knob(
                "Fein",
                KnobSpec::new(-3.0, 3.0, 0.0, Mapping::Linear, Unit::Hz),
            ),
            knob(
                "Obertöne",
                KnobSpec::new(0.0, 15.0, 7.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Tiefe",
                KnobSpec::new(0.0, 60.0, 40.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Güte",
                KnobSpec::new(5.0, 60.0, 25.0, Mapping::Log, Unit::None),
            ),
        ],
    ),
    (
        "X Klick",
        &[
            knob(
                "Empfindl.",
                KnobSpec::new(0.0, 1.0, 0.5, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Länge",
                KnobSpec::new(0.1, 5.0, 1.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Tune",
        &[
            choice(
                "Grundton",
                &[
                    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "H",
                ],
                &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0],
                0,
            ),
            choice(
                "Tonleiter",
                &[
                    "Chromatic",
                    "Major",
                    "Minor",
                    "Major Pentatonic",
                    "Harmonic Minor",
                    "Minor Pentatonic",
                    "Blues",
                    "Dorian",
                    "Mixolydian",
                    "Eigene",
                ],
                &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0],
                0,
            ),
            knob(
                "Tempo",
                KnobSpec::new(0.0, 400.0, 25.0, Mapping::Linear, Unit::Ms),
            ),
            knob(
                "Natürlich",
                KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Feinstimmung",
                KnobSpec::new(-100.0, 100.0, 0.0, Mapping::Linear, Unit::None),
            ),
            choice(
                "Stimmlage",
                &["Bass", "Auto", "Sopran", "Tenor", "Alt"],
                &[0.0, 1.0, 2.0, 3.0, 4.0],
                1,
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
            choice("Modus", &["Natürlich", "Hart"], &[0.0, 1.0], 0),
            choice("Tonart", &["Auto", "Fest"], &[0.0, 1.0], 1),
            knob(
                "Übergang",
                KnobSpec::new(0.0, 400.0, 60.0, Mapping::Linear, Unit::Ms),
            ),
            knob(
                "Toleranz",
                KnobSpec::new(0.0, 50.0, 0.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Vib. Tiefe",
                KnobSpec::new(0.0, 100.0, 0.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Vib. Rate",
                KnobSpec::new(3.0, 9.0, 5.5, Mapping::Linear, Unit::Hz),
            ),
            knob(
                "Vib. Start",
                KnobSpec::new(0.0, 1000.0, 300.0, Mapping::Linear, Unit::Ms),
            ),
            knob(
                "Formant",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Transponieren",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::None),
            ),
            toggle("C", true),
            toggle("C#", true),
            toggle("D", true),
            toggle("D#", true),
            toggle("E", true),
            toggle("F", true),
            toggle("F#", true),
            toggle("G", true),
            toggle("G#", true),
            toggle("A", true),
            toggle("A#", true),
            toggle("H", true),
            knob(
                "Flex",
                KnobSpec::new(0.0, 1.0, 0.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Vibrato",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::None),
            ),
            choice("Live", &["Aus", "An"], &[0.0, 1.0], 0),
            choice("Ziel", &["Tonart", "Melodie"], &[0.0, 1.0], 0),
            choice("Oktave", &["Nächste", "Genau"], &[0.0, 1.0], 0),
            knob(
                "Quelle",
                KnobSpec::new(0.0, 16777215.0, 0.0, Mapping::Linear, Unit::None),
            ),
        ],
    ),
    (
        "Pitch",
        &[
            knob(
                "Halbtöne",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Cent",
                KnobSpec::new(-100.0, 100.0, 0.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Formant",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Doubler",
        &[
            choice("Stimmen", &["2", "3", "4"], &[0.0, 1.0, 2.0], 0),
            knob(
                "Verstimmung",
                KnobSpec::new(0.0, 50.0, 12.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Verzögerung",
                KnobSpec::new(2.0, 60.0, 15.0, Mapping::Linear, Unit::Ms),
            ),
            knob(
                "Bewegung",
                KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Tempo",
                KnobSpec::new(0.05, 3.0, 0.4, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Breite",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Pegel",
                KnobSpec::new(-40.0, 6.0, -6.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Direkt",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Vocoder",
        &[
            choice(
                "Grundton",
                &[
                    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "H",
                ],
                &[0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0],
                0,
            ),
            choice(
                "Akkord",
                &["Einklang", "Major", "Minor", "Quinte"],
                &[0.0, 1.0, 2.0, 3.0],
                1,
            ),
            choice("Oktave", &["1", "2", "3", "4"], &[0.0, 1.0, 2.0, 3.0], 1),
            choice("Bänder", &["16", "20", "24"], &[0.0, 1.0, 2.0], 1),
            knob(
                "Attack",
                KnobSpec::new(0.5, 100.0, 4.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Release",
                KnobSpec::new(5.0, 500.0, 40.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Zischlaute",
                KnobSpec::new(0.0, 1.0, 0.6, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Breite",
                KnobSpec::new(0.0, 1.0, 0.6, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Pegel",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Band",
        &[
            knob(
                "Eingang",
                KnobSpec::new(-12.0, 18.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            choice(
                "Tempo",
                &["7,5 ips", "15 ips", "30 ips"],
                &[0.0, 1.0, 2.0],
                1,
            ),
            knob(
                "Vormagn.",
                KnobSpec::new(0.0, 1.0, 0.6, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Wow",
                KnobSpec::new(0.0, 1.0, 0.1, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Flutter",
                KnobSpec::new(0.0, 1.0, 0.15, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Konsole",
        &[
            choice("Charakter", &["Klar", "Warm", "Dicht"], &[0.0, 1.0, 2.0], 1),
            knob(
                "Drive",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Übersprechen",
                KnobSpec::new(0.0, 1.0, 0.2, Mapping::Linear, Unit::Percent),
            ),
            toggle("Rauschfrei", true),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Amp",
        &[
            choice(
                "Kanal",
                &["Klar", "Crunch", "Lead", "Bass"],
                &[0.0, 1.0, 2.0, 3.0],
                1,
            ),
            knob(
                "Gain",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Bass",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mitten",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Höhen",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Präsenz",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            choice(
                "Box",
                &["Aus", "1x12", "4x12", "Bass"],
                &[0.0, 1.0, 2.0, 3.0],
                2,
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Exciter",
        &[
            knob(
                "Frequenz",
                KnobSpec::new(1500.0, 12000.0, 4000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Höhen",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Mitten",
                KnobSpec::new(0.0, 1.0, 0.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Farbe",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "R Bass",
        &[
            knob(
                "Frequenz",
                KnobSpec::new(40.0, 250.0, 90.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Obertöne",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Original",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Subbass",
                KnobSpec::new(0.0, 1.0, 0.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "S Breite",
        &[
            knob(
                "Breite tief",
                KnobSpec::new(0.0, 2.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Breite hoch",
                KnobSpec::new(0.0, 2.0, 1.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Trennung",
                KnobSpec::new(100.0, 8000.0, 600.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Drehung",
                KnobSpec::new(-45.0, 45.0, 0.0, Mapping::Linear, Unit::None),
            ),
            knob(
                "Mono unter",
                KnobSpec::new(20.0, 500.0, 100.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Tremolo",
        &[
            choice("Art", &["Lautstärke", "Panorama"], &[0.0, 1.0], 0),
            knob(
                "Rate",
                KnobSpec::new(0.1, 20.0, 5.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Tiefe",
                KnobSpec::new(0.0, 1.0, 0.5, Mapping::Linear, Unit::Percent),
            ),
            choice(
                "Form",
                &["Sinus", "Dreieck", "Rechteck", "Sägezahn"],
                &[0.0, 1.0, 2.0, 3.0],
                0,
            ),
            knob(
                "Versatz",
                KnobSpec::new(0.0, 180.0, 0.0, Mapping::Linear, Unit::None),
            ),
        ],
    ),
    (
        "Filter",
        &[
            choice(
                "Art",
                &["Tiefpass", "Hochpass", "Bandpass"],
                &[0.0, 1.0, 2.0],
                0,
            ),
            knob(
                "Frequenz",
                KnobSpec::new(30.0, 18000.0, 2500.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Resonanz",
                KnobSpec::new(0.0, 1.0, 0.35, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "LFO Rate",
                KnobSpec::new(0.05, 20.0, 0.5, Mapping::Log, Unit::Hz),
            ),
            knob(
                "LFO Tiefe",
                KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Hüllkurve",
                KnobSpec::new(-1.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Attack",
                KnobSpec::new(0.1, 100.0, 5.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Release",
                KnobSpec::new(5.0, 1000.0, 150.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Bandecho",
        &[
            knob(
                "Zeit",
                KnobSpec::new(20.0, 2000.0, 380.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Feedback",
                KnobSpec::new(0.0, 1.2, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Hochpass",
                KnobSpec::new(20.0, 2000.0, 120.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Tiefpass",
                KnobSpec::new(500.0, 18000.0, 5000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Gleichlauf",
                KnobSpec::new(0.0, 1.0, 0.25, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Sättigung",
                KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            toggle("Ping Pong", false),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 0.25, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Plate",
        &[
            knob(
                "Abklingen",
                KnobSpec::new(300.0, 10000.0, 1800.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Vorverz.",
                KnobSpec::new(0.0, 200.0, 10.0, Mapping::Linear, Unit::Ms),
            ),
            knob(
                "Dämpfung",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Hochpass",
                KnobSpec::new(20.0, 1000.0, 120.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Breite",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 0.25, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Lin EQ",
        &[
            knob(
                "Hochpass",
                KnobSpec::new(20.0, 1000.0, 20.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Tiefpass",
                KnobSpec::new(1000.0, 20000.0, 20000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Tiefen",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Tiefen Freq",
                KnobSpec::new(30.0, 500.0, 100.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Mitten 1",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mitten 1 Fq",
                KnobSpec::new(40.0, 1000.0, 250.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Mitten 1 Q",
                KnobSpec::new(0.3, 8.0, 0.8, Mapping::Log, Unit::None),
            ),
            knob(
                "Mitten 2",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mitten 2 Fq",
                KnobSpec::new(200.0, 5000.0, 1000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Mitten 2 Q",
                KnobSpec::new(0.3, 8.0, 0.8, Mapping::Log, Unit::None),
            ),
            knob(
                "Mitten 3",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mitten 3 Fq",
                KnobSpec::new(1000.0, 16000.0, 4000.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Mitten 3 Q",
                KnobSpec::new(0.3, 8.0, 0.8, Mapping::Log, Unit::None),
            ),
            knob(
                "Höhen",
                KnobSpec::new(-15.0, 15.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Höhen Freq",
                KnobSpec::new(1500.0, 18000.0, 8000.0, Mapping::Log, Unit::Hz),
            ),
        ],
    ),
    (
        "Raum",
        &[
            choice(
                "Raum",
                &["Kammer", "Studio", "Saal", "Kirche"],
                &[0.0, 1.0, 2.0, 3.0],
                1,
            ),
            knob(
                "Größe",
                KnobSpec::new(0.5, 1.5, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Länge",
                KnobSpec::new(0.3, 1.5, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Vorverz.",
                KnobSpec::new(0.0, 200.0, 0.0, Mapping::Linear, Unit::Ms),
            ),
            knob(
                "Dämpfung",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Hochpass",
                KnobSpec::new(20.0, 1000.0, 80.0, Mapping::Log, Unit::Hz),
            ),
            knob(
                "Breite",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 0.25, Mapping::Linear, Unit::Percent),
            ),
        ],
    ),
    (
        "Stereo M",
        &[
            knob(
                "Breite",
                KnobSpec::new(0.0, 1.0, 0.6, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Mono unter",
                KnobSpec::new(20.0, 500.0, 120.0, Mapping::Log, Unit::Hz),
            ),
            choice(
                "Charakter",
                &["Weich", "Kamm", "Dicht"],
                &[0.0, 1.0, 2.0],
                0,
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Pedal",
        &[
            choice(
                "Art",
                &["Overdrive", "Distortion", "Fuzz", "Boost"],
                &[0.0, 1.0, 2.0, 3.0],
                0,
            ),
            knob(
                "Drive",
                KnobSpec::new(0.0, 1.0, 0.4, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ton",
                KnobSpec::new(0.0, 1.0, 0.5, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Tiefen",
                KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Mix",
                KnobSpec::new(0.0, 1.0, 1.0, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Frische",
        &[
            knob(
                "Bass",
                KnobSpec::new(0.0, 1.0, 0.25, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Tiefmitten",
                KnobSpec::new(0.0, 1.0, 0.15, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Mitten",
                KnobSpec::new(0.0, 1.0, 0.15, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Präsenz",
                KnobSpec::new(0.0, 1.0, 0.25, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Luft",
                KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Breite",
                KnobSpec::new(0.0, 2.0, 1.1, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Atem",
        &[
            knob(
                "Empfindl.",
                KnobSpec::new(0.0, 1.0, 0.5, Mapping::Linear, Unit::Percent),
            ),
            knob(
                "Absenkung",
                KnobSpec::new(0.0, 40.0, 14.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Fade",
                KnobSpec::new(5.0, 100.0, 20.0, Mapping::Log, Unit::Ms),
            ),
            knob(
                "Schutz",
                KnobSpec::new(0.0, 1.0, 0.5, Mapping::Linear, Unit::Percent),
            ),
            toggle("Nur Atem", false),
        ],
    ),
    (
        "Soft Clip",
        &[
            knob(
                "Eingang",
                KnobSpec::new(0.0, 18.0, 0.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Schwelle",
                KnobSpec::new(-24.0, 0.0, -4.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Ausgang",
                KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
            ),
        ],
    ),
    (
        "Loudness",
        &[
            choice(
                "Vorgabe",
                &["Streaming", "Streaming laut", "Rundfunk", "Eigene"],
                &[0.0, 1.0, 2.0, 3.0],
                0,
            ),
            knob(
                "Lautheit",
                KnobSpec::new(-36.0, -5.0, -14.0, Mapping::Linear, Unit::Db),
            ),
            knob(
                "Grenze",
                KnobSpec::new(-9.0, 0.0, -1.0, Mapping::Linear, Unit::Db),
            ),
            toggle("Werte behalten", false),
        ],
    ),
];
