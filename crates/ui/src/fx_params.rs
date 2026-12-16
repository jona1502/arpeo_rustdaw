//! Parametertabelle der eingebauten Effekte, wie sie die Effektfenster als Regler zeigen.
//!
//! Die Tabelle spiegelt eins zu eins die Parametertabelle der Engine (`crates/engine/src/
//! insert.rs`, Moduldoku): gleiche Reihenfolge, gleicher Index `param`, gleiche Bereiche,
//! Standardwerte und Einheiten. Sie muss mit der Engine übereinstimmen, bis das Protokoll die
//! Werte trägt (ADR 0017 Nachtrag, ADR 0019). Die Oberfläche kennt `dsp` nicht, deshalb
//! steht sie hier doppelt.

use crate::widgets::knob::{KnobSpec, Mapping, Unit};

/// Art eines eingebauten Effekts, entspricht `InsertKind` der Engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FxKind {
    /// Parametrischer EQ mit fünf Bändern.
    Eq,
    /// Stereo Delay.
    Delay,
    /// Hall.
    Reverb,
    /// Limiter.
    Limiter,
}

/// Wie ein Parameter bedient wird.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    /// Drehregler.
    Knob(KnobSpec),
    /// Schalter, Wert 0 (aus) oder 1 (ein), die Engine schaltet ab 0,5 ein.
    Toggle {
        /// Standardzustand.
        default: bool,
    },
}

/// Ein Parameter eines Effekts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FxParam {
    /// Beschriftung.
    pub name: &'static str,
    /// Bedienelement mit Bereich und Standard.
    pub control: Control,
}

impl FxParam {
    /// Standardwert, bei Schaltern 0 oder 1.
    pub fn default_value(&self) -> f32 {
        match self.control {
            Control::Knob(spec) => spec.default,
            Control::Toggle { default } => f32::from(u8::from(default)),
        }
    }
}

impl FxKind {
    /// Die Art zum Effektnamen im Modell ("EQ", "Delay", "Reverb", "Limiter"), `None` für
    /// alle anderen Namen.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "EQ" => Some(Self::Eq),
            "Delay" => Some(Self::Delay),
            "Reverb" => Some(Self::Reverb),
            "Limiter" => Some(Self::Limiter),
            _ => None,
        }
    }

    /// Anzahl der Parameter, wie `InsertKind::param_count` der Engine.
    pub fn param_count(self) -> usize {
        match self {
            Self::Eq => EQ_BANDS * 4,
            Self::Delay | Self::Reverb => 5,
            Self::Limiter => 2,
        }
    }

    /// Der Parameter mit dem Engine Index `index`, `None` jenseits der Tabelle.
    pub fn param(self, index: usize) -> Option<FxParam> {
        match self {
            Self::Eq => eq_param(index),
            Self::Delay => DELAY.get(index).copied(),
            Self::Reverb => REVERB.get(index).copied(),
            Self::Limiter => LIMITER.get(index).copied(),
        }
    }
}

/// Anzahl der EQ Bänder.
pub const EQ_BANDS: usize = 5;

/// Name des EQ Bandes (0 bis 4).
pub fn eq_band_name(band: usize) -> &'static str {
    ["Low Shelf", "Peak 1", "Peak 2", "Peak 3", "High Shelf"]
        .get(band)
        .copied()
        .unwrap_or("?")
}

/// Standardfrequenzen der EQ Bänder in Hz.
const EQ_FREQS: [f32; EQ_BANDS] = [100.0, 300.0, 1500.0, 5000.0, 8000.0];

/// Ein Regler als Tabelleneintrag.
const fn knob(name: &'static str, spec: KnobSpec) -> FxParam {
    FxParam {
        name,
        control: Control::Knob(spec),
    }
}

/// Ein EQ Parameter: 0 bis 14 Band mal 3 plus Feld (Frequenz, Güte, Gain), 15 bis 19 Schalter.
fn eq_param(index: usize) -> Option<FxParam> {
    if let Some(band) = index.checked_sub(EQ_BANDS * 3) {
        return (band < EQ_BANDS).then_some(FxParam {
            name: "Band an",
            control: Control::Toggle { default: true },
        });
    }
    let band = index / 3;
    let shelf = band == 0 || band == EQ_BANDS - 1;
    let freq = *EQ_FREQS.get(band)?;
    let q_default = if shelf {
        std::f32::consts::FRAC_1_SQRT_2
    } else {
        1.0
    };
    Some(match index % 3 {
        0 => knob(
            "Freq",
            KnobSpec::new(20.0, 20_000.0, freq, Mapping::Log, Unit::Hz),
        ),
        1 => knob(
            "Q",
            KnobSpec::new(0.1, 20.0, q_default, Mapping::Log, Unit::None),
        ),
        _ => knob(
            "Gain",
            KnobSpec::new(-36.0, 36.0, 0.0, Mapping::Linear, Unit::Db),
        ),
    })
}

const fn percent(default: f32, max: f32) -> KnobSpec {
    KnobSpec::new(0.0, max, default, Mapping::Linear, Unit::Percent)
}

/// Delay: Zeit, Rückkopplung, Mischung, Ping Pong, Dämpfung.
const DELAY: [FxParam; 5] = [
    knob(
        "Zeit",
        KnobSpec::new(0.0, 2000.0, 250.0, Mapping::Log, Unit::Ms),
    ),
    knob("Feedback", percent(0.35, 0.95)),
    knob("Mix", percent(0.3, 1.0)),
    FxParam {
        name: "Ping Pong",
        control: Control::Toggle { default: false },
    },
    knob(
        "Dämpfung",
        KnobSpec::new(100.0, 20_000.0, 8000.0, Mapping::Log, Unit::Hz),
    ),
];

/// Reverb: Raum, Dämpfung, Breite, Mischung, Vorverzögerung.
const REVERB: [FxParam; 5] = [
    knob("Raum", percent(0.5, 1.0)),
    knob("Dämpfung", percent(0.5, 1.0)),
    knob("Breite", percent(1.0, 1.0)),
    knob("Mix", percent(0.3, 1.0)),
    knob(
        "Pre-Delay",
        KnobSpec::new(0.0, 200.0, 0.0, Mapping::Linear, Unit::Ms),
    ),
];

/// Limiter: Obergrenze, Rückstellzeit.
const LIMITER: [FxParam; 2] = [
    knob(
        "Ceiling",
        KnobSpec::new(-60.0, 0.0, 0.0, Mapping::Linear, Unit::Db),
    ),
    knob(
        "Release",
        KnobSpec::new(1.0, 2000.0, 100.0, Mapping::Log, Unit::Ms),
    ),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::knob::{Mapping, Unit};

    fn knob(kind: FxKind, index: usize) -> KnobSpec {
        match kind.param(index).expect("Parameter").control {
            Control::Knob(spec) => spec,
            Control::Toggle { .. } => panic!("Schalter statt Regler"),
        }
    }

    #[test]
    fn names_map_to_kinds_and_unknown_stay_none() {
        assert_eq!(FxKind::from_name("EQ"), Some(FxKind::Eq));
        assert_eq!(FxKind::from_name("Delay"), Some(FxKind::Delay));
        assert_eq!(FxKind::from_name("Reverb"), Some(FxKind::Reverb));
        assert_eq!(FxKind::from_name("Limiter"), Some(FxKind::Limiter));
        for other in ["Comp", "Sat", "DeEss", "Gate", "", "eq"] {
            assert_eq!(FxKind::from_name(other), None, "{other}");
        }
    }

    #[test]
    fn counts_match_the_engine_table() {
        assert_eq!(FxKind::Eq.param_count(), 20);
        assert_eq!(FxKind::Delay.param_count(), 5);
        assert_eq!(FxKind::Reverb.param_count(), 5);
        assert_eq!(FxKind::Limiter.param_count(), 2);
        for kind in [FxKind::Eq, FxKind::Delay, FxKind::Reverb, FxKind::Limiter] {
            assert!(kind.param(kind.param_count() - 1).is_some());
            assert!(kind.param(kind.param_count()).is_none());
        }
    }

    #[test]
    fn eq_indices_follow_band_times_three_plus_field() {
        let freq_default = [100.0, 300.0, 1500.0, 5000.0, 8000.0];
        for (band, &freq) in freq_default.iter().enumerate() {
            let f = knob(FxKind::Eq, band * 3);
            assert_eq!((f.min, f.max, f.default), (20.0, 20_000.0, freq));
            assert_eq!((f.unit, f.mapping), (Unit::Hz, Mapping::Log));
            let q = knob(FxKind::Eq, band * 3 + 1);
            assert_eq!((q.min, q.max, q.unit), (0.1, 20.0, Unit::None));
            let shelf = band == 0 || band == EQ_BANDS - 1;
            let q_default = if shelf {
                std::f32::consts::FRAC_1_SQRT_2
            } else {
                1.0
            };
            assert!((q.default - q_default).abs() < 1e-4, "Q Band {band}");
            let g = knob(FxKind::Eq, band * 3 + 2);
            assert_eq!(
                (g.min, g.max, g.default, g.unit),
                (-36.0, 36.0, 0.0, Unit::Db)
            );
            let on = FxKind::Eq.param(15 + band).expect("Schalter");
            assert_eq!(on.control, Control::Toggle { default: true });
            assert_eq!(on.default_value(), 1.0);
        }
        assert_eq!(eq_band_name(0), "Low Shelf");
        assert_eq!(eq_band_name(4), "High Shelf");
    }

    #[test]
    fn delay_table_matches_the_engine() {
        let time = knob(FxKind::Delay, 0);
        assert_eq!(
            (time.min, time.max, time.default, time.unit),
            (0.0, 2000.0, 250.0, Unit::Ms)
        );
        let fb = knob(FxKind::Delay, 1);
        assert_eq!(
            (fb.min, fb.max, fb.default, fb.unit),
            (0.0, 0.95, 0.35, Unit::Percent)
        );
        let mix = knob(FxKind::Delay, 2);
        assert_eq!(
            (mix.min, mix.max, mix.default, mix.unit),
            (0.0, 1.0, 0.3, Unit::Percent)
        );
        assert_eq!(
            FxKind::Delay.param(3).expect("Ping Pong").control,
            Control::Toggle { default: false }
        );
        let damp = knob(FxKind::Delay, 4);
        assert_eq!(
            (damp.min, damp.max, damp.default, damp.unit),
            (100.0, 20_000.0, 8000.0, Unit::Hz)
        );
    }

    #[test]
    fn reverb_and_limiter_tables_match_the_engine() {
        let expect = [
            (0.0, 1.0, 0.5),
            (0.0, 1.0, 0.5),
            (0.0, 1.0, 1.0),
            (0.0, 1.0, 0.3),
        ];
        for (i, (lo, hi, def)) in expect.into_iter().enumerate() {
            let k = knob(FxKind::Reverb, i);
            assert_eq!(
                (k.min, k.max, k.default, k.unit),
                (lo, hi, def, Unit::Percent),
                "{i}"
            );
        }
        let pre = knob(FxKind::Reverb, 4);
        assert_eq!(
            (pre.min, pre.max, pre.default, pre.unit),
            (0.0, 200.0, 0.0, Unit::Ms)
        );
        let ceil = knob(FxKind::Limiter, 0);
        assert_eq!(
            (ceil.min, ceil.max, ceil.default, ceil.unit),
            (-60.0, 0.0, 0.0, Unit::Db)
        );
        let rel = knob(FxKind::Limiter, 1);
        assert_eq!(
            (rel.min, rel.max, rel.default, rel.unit),
            (1.0, 2000.0, 100.0, Unit::Ms)
        );
    }

    #[test]
    fn every_default_lies_inside_its_range_and_has_a_name() {
        for kind in [FxKind::Eq, FxKind::Delay, FxKind::Reverb, FxKind::Limiter] {
            for i in 0..kind.param_count() {
                let p = kind.param(i).expect("Parameter");
                assert!(!p.name.is_empty());
                if let Control::Knob(s) = p.control {
                    assert!(
                        s.min < s.max && (s.min..=s.max).contains(&s.default),
                        "{kind:?} {i}"
                    );
                }
            }
        }
    }
}
