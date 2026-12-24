//! Lautheitsmesser: laesst das Signal unveraendert durch und haelt nur die Einstellungen.
//!
//! Gemessen wird nicht hier. LUFS mit Gating, Lautheitsspanne und True Peak brauchen Histogramme
//! und eine vierfache Rate, das rechnet ein Messthread der `app` mit derselben Messung wie beim
//! Master (ADR 0076). Die Engine reicht ihm die Frames dieses Platzes ueber einen Ring. Der Audio
//! Thread kopiert also nur, und Anzeige, Master und Export koennen nicht auseinanderlaufen.

use super::{Param, RackEffect, Unit};
use crate::effect::Effect;

/// Regler von [`Loudness`], die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 4] = [
    // Lautheit (das Ziel) und Grenze gelten nur bei "Eigene", die Werte der anderen stehen im Fenster.
    Param::choice(
        "Vorgabe",
        &["Streaming", "Streaming laut", "Rundfunk", "Eigene"],
        0,
    ),
    Param::linear("Lautheit", (-36.0, -5.0), -14.0, Unit::Db),
    Param::linear("Grenze", (-9.0, 0.0), -1.0, Unit::Db),
    Param::toggle("Werte behalten", false),
];

/// Nummer des Schalters "Werte behalten".
const KEEP: usize = 3;

/// Lautheitsmesser, siehe Moduldoku.
#[derive(Clone, Copy, Debug, Default)]
pub struct Loudness {
    keep: bool,
}

impl Loudness {
    #[must_use]
    pub fn new(_sample_rate: f32) -> Self {
        Self::default()
    }

    /// Ob die Messwerte Start und Sprung ueberleben sollen.
    #[must_use]
    pub fn keeps(&self) -> bool {
        self.keep
    }
}

impl Effect for Loudness {
    /// Endliche Werte gehen bitgleich durch, NaN und unendliche werden 0.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for v in left.iter_mut().chain(right) {
            if !v.is_finite() {
                *v = 0.0;
            }
        }
    }

    fn reset(&mut self) {}

    fn set_sample_rate(&mut self, _: f32) {}
}

impl RackEffect for Loudness {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(value) = PARAMS.get(index).and_then(|p| p.accept(value)) else {
            return;
        };
        if index == KEEP {
            self.keep = value >= 0.5;
        }
    }

    /// Das Fenster der Kurzzeit Lautheit: so lange laeuft die Kette nach dem letzten Ton weiter,
    /// damit die Anzeige mit echter Stille ausklingt statt stehen zu bleiben.
    fn silent_gap_ms(&self) -> f32 {
        3_000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::noise;

    #[test]
    fn passes_the_checks_of_the_rack() {
        checks::check(|sr| Box::new(Loudness::new(sr)));
    }

    #[test]
    fn the_signal_comes_out_bit_identical_in_every_position() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for (index, p) in PARAMS.iter().enumerate() {
                for value in [p.min, p.max] {
                    let mut fx = Loudness::new(sr);
                    fx.set_param(index, value);
                    assert_eq!(fx.latency_samples(), 0);
                    let mut l = noise(4_800, 3);
                    let mut r = noise(4_800, 4);
                    // Auch weit ueber Vollaussteuerung und winzig klein.
                    (l[5], r[6], l[7], r[8]) = (40.0, -1e-39, f32::MIN_POSITIVE, -0.0);
                    let bits = |x: &[f32]| x.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
                    let before = (bits(&l), bits(&r));
                    for (l, r) in l.chunks_mut(37).zip(r.chunks_mut(37)) {
                        fx.process(l, r);
                    }
                    assert!(before == (bits(&l), bits(&r)), "{} {value}", p.name);
                }
            }
        }
    }

    #[test]
    fn numbers_and_choices_never_change() {
        // Projekte speichern Kurzname, Nummer und Wert.
        let names = PARAMS.map(|p| p.name);
        assert_eq!(names, ["Vorgabe", "Lautheit", "Grenze", "Werte behalten"]);
        let super::super::Map::Choice(labels) = PARAMS[0].map else {
            panic!("keine Wahl");
        };
        assert_eq!(
            labels,
            ["Streaming", "Streaming laut", "Rundfunk", "Eigene"]
        );
        let mut fx = Loudness::new(48_000.0);
        assert!(!fx.keeps());
        fx.set_param(3, 1.0);
        assert!(fx.keeps());
        fx.set_param(3, f32::NAN);
        fx.set_param(4, 0.0);
        assert!(fx.keeps());
    }
}
