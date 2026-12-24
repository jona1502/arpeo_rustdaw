//! Gemeinsamer Vertrag der Studio Effekte: jeder beschreibt seine Regler in einer Tabelle.
//!
//! Die Engine baut sie ausserhalb des Audio Threads, `app` leitet die Automation aus der Tabelle
//! ab und die Oberflaeche ihre Regler. Ein neuer Effekt braucht nur seine Datei und einen
//! Eintrag in der Liste der Arten.

use crate::effect::Effect;

#[cfg(test)]
pub(crate) mod checks;
mod util;

/// Verstaerker und Lautsprecher fuer Gitarre und Bass.
pub mod amp;
/// Filter mit LFO und Huellkurve.
pub mod auto_filter;
/// Bass durch Obertoene auf kleinen Lautsprechern hoerbar machen.
pub mod bass_enhancer;
/// Hochpass, Gate, EQ und Kompressor in einem.
pub mod channel_strip;
/// Waerme und Uebersprechen eines Mischpults.
pub mod console;
/// Knackser entfernen.
pub mod declick;
/// Zusaetzliche Stimmen mit kleiner Verstimmung und Verzoegerung.
pub mod doubler;
/// Equalizer, dessen Baender auf den Pegel reagieren.
pub mod dynamic_eq;
/// Obertoene fuer die Hoehen.
pub mod exciter;
/// Netzbrummen und seine Obertoene entfernen.
pub mod hum_remover;
/// Breite des Stereobilds, getrennt fuer Tiefen und Hoehen.
pub mod imager;
/// Leises anheben und Lautes senken mit zwei Reglern.
pub mod level_lift;
/// Lautheit mit fester Obergrenze.
pub mod maximizer;
/// Kompressor mit vier Baendern.
pub mod multiband;
/// Rauschen einer Stimme mit einem Regler senken, ohne Verzoegerung.
pub mod noise_fader;
/// Sanfter EQ, der im selben Bereich zugleich hebt und senkt.
pub mod passive_eq;
/// Tonhoehe und Formanten verschieben.
pub mod pitch_shifter;
/// Hallplatte.
pub mod plate;
/// Vorverstaerker mit drei EQ Baendern nach Art der Konsolen aus den Siebzigern.
pub mod preamp73;
/// Haelt eine Stimme auf gleichem Pegel.
pub mod rider;
/// Klang einer Bandmaschine.
pub mod tape;
/// Echo mit Bandklang.
pub mod tape_echo;
/// Einschwingen und Ausklang getrennt formen.
pub mod transient_shaper;
/// Lautstaerke oder Panorama im Takt bewegen.
pub mod tremolo;
/// Tonhoehe einer Stimme auf eine Tonleiter ziehen.
pub mod tuner;
/// Kompressor mit den Kennlinien alter Studiogeraete.
pub mod vintage_comp;
/// Kompressor fuer Stimmen mit einem Regler.
pub mod vocal_comp;
/// Stimme auf einen eingebauten Klang legen.
pub mod vocoder;

/// Kennlinie eines Reglers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Map {
    /// Gleichmaessig.
    Linear,
    /// Logarithmisch, das Minimum liegt ueber 0.
    Log,
    /// Schalter, 0 aus und 1 an.
    Toggle,
    /// Wahl, die Werte sind 0, 1, 2 und so weiter. Die Namen stehen im Fenster des Effekts.
    Choice(&'static [&'static str]),
}

/// Einheit der Anzeige.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    None,
    Hz,
    Db,
    Ms,
    /// Anteil, 1 ist 100 Prozent.
    Percent,
}

/// Ein Regler: Name im Fenster (deutsch, kurz), Bereich, Vorgabe, Kennlinie und Einheit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    pub name: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    pub map: Map,
    pub unit: Unit,
}

impl Param {
    #[must_use]
    pub const fn linear(name: &'static str, range: (f32, f32), default: f32, unit: Unit) -> Self {
        let (min, max) = range;
        Self {
            name,
            min,
            max,
            default,
            map: Map::Linear,
            unit,
        }
    }

    #[must_use]
    pub const fn log(name: &'static str, range: (f32, f32), default: f32, unit: Unit) -> Self {
        Self {
            map: Map::Log,
            ..Self::linear(name, range, default, unit)
        }
    }

    /// Anteil von 0 bis 1.
    #[must_use]
    pub const fn percent(name: &'static str, default: f32) -> Self {
        Self::linear(name, (0.0, 1.0), default, Unit::Percent)
    }

    #[must_use]
    pub const fn toggle(name: &'static str, on: bool) -> Self {
        Self {
            map: Map::Toggle,
            ..Self::linear(name, (0.0, 1.0), if on { 1.0 } else { 0.0 }, Unit::None)
        }
    }

    #[must_use]
    pub const fn choice(
        name: &'static str,
        labels: &'static [&'static str],
        default: usize,
    ) -> Self {
        let max = labels.len().saturating_sub(1) as f32;
        Self {
            map: Map::Choice(labels),
            ..Self::linear(name, (0.0, max), default as f32, Unit::None)
        }
    }

    /// `value` im Bereich, bei einer Wahl auf eine Stufe gerundet. Nicht endlich ergibt `None`.
    #[must_use]
    pub fn accept(&self, value: f32) -> Option<f32> {
        let value = value.is_finite().then(|| value.clamp(self.min, self.max))?;
        Some(match self.map {
            Map::Linear | Map::Log => value,
            Map::Toggle | Map::Choice(_) => value.round(),
        })
    }
}

/// Ein Effekt mit Reglertabelle.
pub trait RackEffect: Effect + Send {
    /// Die Regler, der Index gilt in [`RackEffect::set_param`]. Aendert sich nie, denn Projekte
    /// speichern den Index.
    fn params(&self) -> &'static [Param];

    /// Setzt einen Regler im Audio Thread, ohne Allokation. Geklemmt wird mit [`Param::accept`],
    /// ein fremder Index oder ein nicht endlicher Wert aendert nichts. Stetige Werte gleiten.
    fn set_param(&mut self, index: usize, value: f32);

    /// Verzoegerung in Samples. Fest nach dem Bau, unabhaengig von den Reglern.
    fn latency_samples(&self) -> usize {
        0
    }

    /// Laengste Stille in ms, nach der noch etwas herauskommen kann.
    fn silent_gap_ms(&self) -> f32 {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PARAMS: [Param; 3] = [
        Param::linear("Pegel", (0.0, 2.0), 1.0, Unit::None),
        Param::choice("Art", &["a", "b", "c"], 1),
        Param::log("Ton", (20.0, 20_000.0), 1_000.0, Unit::Hz),
    ];

    struct Level(f32);

    impl Effect for Level {
        fn reset(&mut self) {}
        fn set_sample_rate(&mut self, _: f32) {}
        fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
            for v in left.iter_mut().chain(right) {
                *v = crate::sanitize::sanitize(*v * self.0);
            }
        }
    }

    impl RackEffect for Level {
        fn params(&self) -> &'static [Param] {
            &PARAMS
        }
        fn set_param(&mut self, index: usize, value: f32) {
            if index == 0 {
                self.0 = PARAMS[0].accept(value).unwrap_or(self.0);
            }
        }
    }

    #[test]
    fn values_stay_in_range_and_choices_snap() {
        let [level, choice, _] = PARAMS;
        assert_eq!(level.accept(5.0), Some(2.0));
        assert_eq!(level.accept(f32::NAN), None);
        assert_eq!(
            (choice.accept(1.4), choice.accept(9.0)),
            (Some(1.0), Some(2.0))
        );
    }

    #[test]
    fn a_simple_effect_passes_the_checks() {
        checks::check(|_| Box::new(Level(1.0)));
    }
}
