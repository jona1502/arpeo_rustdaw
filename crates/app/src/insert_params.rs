//! Parameter der eingebauten Effekte für die Automation (ADR 0040, Schritt 3): ordnet den
//! normalisierten Wert einer Lane (0 bis 1) dem Wert des Effekts zu.
//!
//! Das Modell kennt keine Parameter der Effekte, die Engine rechnet in ihren Einheiten
//! (Tabelle in `crates/engine/src/insert.rs`), die Oberfläche hat ihre Regler in
//! `rustdaw_ui::fx_params`. Dieses Modul hält dieselbe Tabelle noch einmal, ohne `ui`
//! (das gibt es nur mit dem Feature `gui`), und baut daraus je Parameter einen
//! [`ParamDescriptor`]: `denormalize` bildet den Lane Wert ab, in der Kurve des Reglers
//! (linear oder logarithmisch, bei Schaltern und Wahl gestuft). Mit dem Feature `gui` prüft ein
//! Test, dass die Abbildung der des Reglers entspricht, Punkt für Punkt.
//!
//! * **`ParamId`.** In der Lane ist `ParamId(n)` der Parameter `n` der Engine Tabelle des
//!   Effekts im Platz. Ob ein Plugin später dieselbe Zählung nutzt, klärt ADR 0023.
//! * **Logarithmisch mit Minimum 0.** Die Kennlinie der Regler verschiebt dann um `1 - min`, damit
//!   das Minimum bei 1 liegt (Delay Zeit, Hold, Hochpass). Der Descriptor kennt nur `min > 0`: er
//!   deckt `min + Verschiebung` bis `max + Verschiebung` ab, [`ParamScale`] zieht die Verschiebung
//!   wieder ab.
//! * **Nicht automatisierbar** sind: die Stufenzahl des Phasers (Wahl aus 4, 6, 8, 12, nicht
//!   gleichmäßig verteilt), das 2x Oversampling der Sättigung (ändert den Rechenweg), der
//!   Hörmodus des De Essers (Abhörhilfe) und jeder Regler, der die Latenz ändert (ADR 0074).

use std::f32::consts::FRAC_1_SQRT_2;
use std::sync::Arc;

use rustdaw_dsp::rack::{self, Param, RackKind};
use rustdaw_engine::{InsertKind, ParamScale};
use rustdaw_model::{Curve, ParamDescriptor, ParamId};

/// Kennlinie eines Parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Map {
    Linear,
    Log,
    /// Auf `n` gleichmäßig verteilte Werte gestuft (Schalter: 2).
    Steps(u32),
}

/// Bereich und Kennlinie eines Parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Spec {
    min: f32,
    max: f32,
    map: Map,
    automatable: bool,
}

const fn lin(min: f32, max: f32) -> Spec {
    Spec {
        min,
        max,
        map: Map::Linear,
        automatable: true,
    }
}

const fn log(min: f32, max: f32) -> Spec {
    Spec {
        map: Map::Log,
        ..lin(min, max)
    }
}

/// Schalter: 0 aus, 1 ein (die Engine schaltet ab 0,5).
const fn toggle() -> Spec {
    steps(0.0, 1.0, 2)
}

const fn steps(min: f32, max: f32, n: u32) -> Spec {
    Spec {
        map: Map::Steps(n),
        ..lin(min, max)
    }
}

const fn fixed(spec: Spec) -> Spec {
    Spec {
        automatable: false,
        ..spec
    }
}

/// Anteil 0 bis 1.
const UNIT: Spec = lin(0.0, 1.0);

/// Die Art zum Effektnamen im Modell, wie `FxKind::from_name` der Oberfläche ("EQ", "Comp",
/// "Sat", "DeEss" und so weiter), `None` für alle anderen Namen.
pub fn kind_from_name(name: &str) -> Option<InsertKind> {
    Some(match name {
        "Denoise" => InsertKind::Denoise,
        "EQ" => InsertKind::Eq,
        "Delay" => InsertKind::Delay,
        "Reverb" => InsertKind::Reverb,
        "Limiter" => InsertKind::Limiter,
        "Comp" => InsertKind::Compressor,
        "Chorus" => InsertKind::Chorus,
        "Flanger" => InsertKind::Flanger,
        "Phaser" => InsertKind::Phaser,
        "Sat" => InsertKind::Saturation,
        "Bitcrusher" => InsertKind::Bitcrusher,
        "Gate" => InsertKind::Gate,
        "DeEss" => InsertKind::DeEsser,
        _ => InsertKind::Rack(RackKind::from_name(name)?),
    })
}

/// Bereich und Kennlinie eines Reglers der Studio Effekte.
fn rack_spec(param: &Param) -> Spec {
    let map = match param.map {
        rack::Map::Linear => Map::Linear,
        rack::Map::Log => Map::Log,
        rack::Map::Toggle => Map::Steps(2),
        rack::Map::Choice(labels) => Map::Steps(labels.len() as u32),
    };
    Spec {
        map,
        automatable: !param.latency && !param.track,
        ..lin(param.min, param.max)
    }
}

/// Ob der Parameter `param` der Art ihre Latenz ändert (ADR 0074). Solche Werte warten während
/// einer Aufnahme ([`crate::insert_sync::Hold`]).
pub fn switches_latency(kind: InsertKind, param: u8) -> bool {
    let InsertKind::Rack(kind) = kind else {
        return false;
    };
    let params = kind.params().get(usize::from(param));
    params.is_some_and(|p| p.latency)
}

/// Bereich und Kennlinie des Parameters `param` der Art, `None` jenseits der Tabelle.
fn spec(kind: InsertKind, param: u8) -> Option<Spec> {
    let i = usize::from(param);
    let table: &[Spec] = match kind {
        InsertKind::Eq => {
            return match i {
                0..15 => Some(match i % 3 {
                    0 => log(20.0, 20_000.0),
                    1 => log(0.1, 20.0),
                    _ => lin(-36.0, 36.0),
                }),
                15..20 => Some(toggle()),
                _ => None,
            };
        }
        InsertKind::Delay => &[
            log(0.0, 2000.0),
            lin(0.0, 0.95),
            UNIT,
            toggle(),
            log(100.0, 20_000.0),
        ],
        InsertKind::Reverb => &[UNIT, UNIT, UNIT, UNIT, lin(0.0, 200.0)],
        InsertKind::Limiter => &[lin(-60.0, 0.0), log(1.0, 2000.0)],
        InsertKind::Compressor => &[
            lin(-80.0, 0.0),
            log(1.0, 100.0),
            lin(0.0, 48.0),
            log(0.01, 500.0),
            log(1.0, 5000.0),
            lin(-24.0, 36.0),
            UNIT,
            toggle(),
            toggle(),
            steps(0.0, 1.0, 2),
            log(0.0, 2000.0),
            UNIT,
        ],
        InsertKind::Chorus => &[
            log(0.05, 10.0),
            UNIT,
            lin(5.0, 30.0),
            lin(-0.8, 0.8),
            UNIT,
            UNIT,
            steps(2.0, 3.0, 2),
        ],
        InsertKind::Flanger => &[
            log(0.01, 20.0),
            UNIT,
            log(0.2, 8.0),
            lin(-0.95, 0.95),
            UNIT,
            UNIT,
        ],
        InsertKind::Phaser => &[
            log(0.01, 20.0),
            UNIT,
            log(100.0, 8000.0),
            lin(-0.95, 0.95),
            UNIT,
            UNIT,
            fixed(steps(4.0, 12.0, 4)),
        ],
        InsertKind::Saturation => &[
            steps(0.0, 3.0, 4),
            lin(0.0, 40.0),
            lin(-24.0, 12.0),
            UNIT,
            log(200.0, 20_000.0),
            fixed(toggle()),
        ],
        InsertKind::Bitcrusher => &[lin(1.0, 24.0), log(100.0, 192_000.0), UNIT],
        InsertKind::Gate => &[
            lin(-80.0, 0.0),
            lin(0.0, 80.0),
            log(1.0, 100.0),
            log(0.01, 500.0),
            log(0.0, 2000.0),
            log(1.0, 5000.0),
            lin(0.0, 24.0),
            log(0.0, 2000.0),
            log(0.0, 20_000.0),
        ],
        InsertKind::DeEsser => &[
            log(1000.0, 16_000.0),
            log(0.3, 10.0),
            steps(0.0, 1.0, 2),
            lin(-60.0, 0.0),
            log(1.0, 100.0),
            log(0.01, 50.0),
            log(1.0, 1000.0),
            steps(0.0, 1.0, 2),
            fixed(toggle()),
        ],
        InsertKind::Denoise => &[UNIT, UNIT],
        InsertKind::Rack(kind) => return kind.params().get(i).map(rack_spec),
        // Plugins haben eigene Regler, die nicht über die Engine gehen.
        InsertKind::External(_) => &[],
    };
    table.get(i).copied()
}

/// Startwert des Parameters `param` der Art, wie ihn eine frische Instanz hat. `None` jenseits der
/// Tabelle und bei Plugins.
pub fn param_start(kind: InsertKind, param: u8) -> Option<f32> {
    let table: &[f32] = match kind {
        InsertKind::Eq => &[
            100.0,
            FRAC_1_SQRT_2,
            0.0,
            300.0,
            1.0,
            0.0,
            1500.0,
            1.0,
            0.0,
            5000.0,
            1.0,
            0.0,
            8000.0,
            FRAC_1_SQRT_2,
            0.0,
            1.0,
            1.0,
            1.0,
            1.0,
            1.0,
        ],
        InsertKind::Delay => &[250.0, 0.35, 0.3, 0.0, 8000.0],
        InsertKind::Reverb => &[0.5, 0.5, 1.0, 0.3, 0.0],
        InsertKind::Limiter => &[0.0, 100.0],
        InsertKind::Compressor => &[
            -18.0, 2.0, 6.0, 10.0, 100.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
        InsertKind::Chorus => &[0.8, 0.5, 12.0, 0.0, 0.5, 1.0, 3.0],
        InsertKind::Flanger => &[0.3, 0.7, 2.0, 0.5, 0.5, 0.5],
        InsertKind::Phaser => &[0.4, 0.7, 1000.0, 0.3, 0.5, 0.5, 4.0],
        InsertKind::Saturation => &[0.0, 6.0, 0.0, 1.0, 20_000.0, 1.0],
        InsertKind::Bitcrusher => &[8.0, 12_000.0, 1.0],
        InsertKind::Gate => &[-40.0, 80.0, 100.0, 1.0, 50.0, 100.0, 3.0, 0.0, 0.0],
        InsertKind::DeEsser => &[6500.0, 2.0, 0.0, -30.0, 4.0, 0.5, 50.0, 0.0, 0.0],
        InsertKind::Denoise => &[0.5, 0.0],
        InsertKind::Rack(kind) => {
            return kind.params().get(usize::from(param)).map(|p| p.default);
        }
        InsertKind::External(_) => &[],
    };
    table.get(usize::from(param)).copied()
}

/// Die Abbildung des Parameters `param` der Art für die Engine, `None` für einen Parameter
/// jenseits der Tabelle und für einen, der nicht automatisierbar ist.
pub fn param_scale(kind: InsertKind, param: u8) -> Option<ParamScale> {
    let s = spec(kind, param).filter(|s| s.automatable)?;
    // Logarithmisch mit Minimum 0 oder darunter: verschieben, damit das Minimum bei 1 liegt.
    let offset = if s.map == Map::Log && s.min <= 0.0 {
        1.0 - s.min
    } else {
        0.0
    };
    let (min, max) = (s.min + offset, s.max + offset);
    let curve = match s.map {
        Map::Linear => Curve::Linear,
        Map::Log => Curve::Exponential,
        Map::Steps(n) => Curve::Stepped { steps: n },
    };
    let descriptor = ParamDescriptor::new(ParamId(u32::from(param)), "param", min, max, min)
        .ok()?
        .with_curve(curve)
        .ok()?;
    Some(ParamScale::new(Arc::new(descriptor), offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OLD: [InsertKind; 13] = [
        InsertKind::Eq,
        InsertKind::Delay,
        InsertKind::Reverb,
        InsertKind::Limiter,
        InsertKind::Compressor,
        InsertKind::Chorus,
        InsertKind::Flanger,
        InsertKind::Phaser,
        InsertKind::Saturation,
        InsertKind::Bitcrusher,
        InsertKind::Gate,
        InsertKind::DeEsser,
        InsertKind::Denoise,
    ];

    fn kinds() -> impl Iterator<Item = InsertKind> {
        let rack = RackKind::ALL.iter().map(|&k| InsertKind::Rack(k));
        OLD.into_iter().chain(rack)
    }

    #[test]
    fn every_parameter_of_the_engine_table_has_a_spec_and_none_beyond() {
        for kind in kinds() {
            for p in 0..kind.param_count() {
                assert!(spec(kind, p).is_some(), "{kind:?} {p}");
            }
            assert!(spec(kind, kind.param_count()).is_none(), "{kind:?}");
            assert!(param_scale(kind, kind.param_count()).is_none());
        }
    }

    #[test]
    fn every_automatable_parameter_builds_a_scale_that_stays_in_its_range() {
        for kind in kinds() {
            for p in 0..kind.param_count() {
                let s = spec(kind, p).unwrap();
                let Some(scale) = param_scale(kind, p) else {
                    assert!(!s.automatable, "{kind:?} {p}");
                    continue;
                };
                assert!(s.automatable);
                let (lo, hi) = (scale.value(0.0), scale.value(1.0));
                assert!(
                    (lo - s.min).abs() <= s.min.abs() * 1e-5 + 1e-5,
                    "{kind:?} {p}: {lo}"
                );
                assert!(
                    (hi - s.max).abs() <= s.max.abs() * 1e-5 + 1e-5,
                    "{kind:?} {p}: {hi}"
                );
                for k in 0..=20 {
                    let v = scale.value(k as f32 / 20.0);
                    assert!(
                        v.is_finite() && v >= s.min - 1e-3 && v <= s.max + 1e-3,
                        "{kind:?} {p}: {v}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_few_parameters_that_stay_off_are_the_documented_ones() {
        let off = |tune: bool| {
            let kinds = kinds().filter(move |k| (*k == InsertKind::Rack(RackKind::Tuner)) == tune);
            kinds
                .flat_map(|k| (0..k.param_count()).map(move |p| (k, p)))
                .filter(|&(k, p)| param_scale(k, p).is_none())
        };
        let others: Vec<_> = off(false).collect();
        assert_eq!(
            others,
            [
                (InsertKind::Phaser, 6),
                (InsertKind::Saturation, 5),
                (InsertKind::DeEsser, 8)
            ]
        );
        // Live schaltet die Latenz, die Quelle nennt eine Spur.
        let params = RackKind::Tuner.params();
        let tune: Vec<_> = off(true)
            .map(|(_, p)| params[usize::from(p)].name)
            .collect();
        assert_eq!(tune, ["Live", "Quelle"]);
    }

    /// Die Startwerte sind die der Engine: gesetzt ändern sie an einer frischen Instanz nichts.
    #[test]
    fn start_values_are_those_of_a_fresh_instance() {
        // Laut ueber 0 dBFS fuer den Limiter, leise unter der Schwelle des Gates, lang genug fuer
        // die 250 ms des Delays.
        let tone = |i: usize| {
            let level = [1.6, 0.012, 0.3, 0.004][i / 4_800 % 4];
            level * (0.7 * (0.03 * i as f32).sin() + 0.3 * (0.9 * i as f32).sin())
        };
        let play = |kind, set: Option<(u8, f32)>| {
            let mut chain = rustdaw_engine::InsertChain::new(48_000.0);
            chain.set_kind(0, Some(kind));
            if let Some((param, value)) = set {
                assert!(chain.set_param(0, param, value));
            }
            let mut left: Vec<f32> = (0..28_800).map(tone).collect();
            let mut right: Vec<f32> = left.iter().map(|x| 0.6 * x).collect();
            chain.process(&mut left, &mut right);
            left.append(&mut right);
            left
        };
        for kind in kinds() {
            let want = play(kind, None);
            for param in 0..kind.param_count() {
                let start = param_start(kind, param).unwrap();
                let got = play(kind, Some((param, start)));
                let off = got.iter().zip(&want).map(|(a, b)| (a - b).abs());
                let off = off.fold(0.0, f32::max);
                assert!(off < 1e-4, "{kind:?} {param} auf {start}: {off}");
            }
            assert_eq!(param_start(kind, kind.param_count()), None);
        }
    }

    #[test]
    fn a_param_that_switches_the_latency_has_no_lane() {
        let live = Param::choice("Live", &["Aus", "An"], 0);
        assert!(rack_spec(&live).automatable);
        assert!(!rack_spec(&live.with_latency()).automatable);
        // Auch die Wahl einer Spur ist nichts für eine Lane.
        assert!(!rack_spec(&Param::track("Quelle")).automatable);
    }

    #[test]
    fn linear_log_and_stepped_parameters_denormalize_as_expected() {
        // Limiter Obergrenze linear -60 bis 0 dBFS.
        let ceiling = param_scale(InsertKind::Limiter, 0).unwrap();
        assert_eq!(ceiling.value(0.5), -30.0);
        // Limiter Release logarithmisch 1 bis 2000 ms: die Mitte ist das geometrische Mittel.
        let release = param_scale(InsertKind::Limiter, 1).unwrap();
        assert!((release.value(0.5) - 2000.0f32.sqrt()).abs() < 0.01);
        // Delay Zeit logarithmisch ab 0: verschoben um 1, das Minimum bleibt 0.
        let time = param_scale(InsertKind::Delay, 0).unwrap();
        assert_eq!(time.value(0.0), 0.0);
        assert!((time.value(0.5) - (2001.0f32.sqrt() - 1.0)).abs() < 0.01);
        assert!((time.value(1.0) - 2000.0).abs() < 0.01);
        // Schalter und Wahl sind gestuft: Ping Pong, Chorus Stimmen 2 oder 3.
        let ping = param_scale(InsertKind::Delay, 3).unwrap();
        assert_eq!((ping.value(0.2), ping.value(0.8)), (0.0, 1.0));
        let voices = param_scale(InsertKind::Chorus, 6).unwrap();
        assert_eq!((voices.value(0.3), voices.value(0.9)), (2.0, 3.0));
        let mode = param_scale(InsertKind::Saturation, 0).unwrap();
        let values: Vec<f32> = [0.0, 0.34, 0.6, 1.0]
            .iter()
            .map(|&n| mode.value(n))
            .collect();
        assert_eq!(values, vec![0.0, 1.0, 2.0, 3.0]);
        // NaN gibt den Anfang des Bereichs (Standard des Descriptors).
        assert_eq!(ceiling.value(f32::NAN), -60.0);
    }

    #[test]
    fn names_map_to_the_kinds_of_the_ui_table() {
        for (name, kind) in [
            ("EQ", InsertKind::Eq),
            ("Comp", InsertKind::Compressor),
            ("Sat", InsertKind::Saturation),
            ("DeEss", InsertKind::DeEsser),
        ] {
            assert_eq!(kind_from_name(name), Some(kind));
        }
        assert_eq!(kind_from_name("Fremdes Plugin"), None);
    }

    /// Die Tabelle stimmt mit den Reglern der Oberfläche überein (nur mit dem Feature `gui`).
    #[cfg(feature = "gui")]
    mod against_the_ui {
        use super::*;
        use rustdaw_ui::fx_params::{Control, FxKind};
        use rustdaw_ui::song::inserts::EFFECTS;

        #[test]
        fn names_and_counts_agree_with_the_ui() {
            for effect in EFFECTS {
                let ui = FxKind::from_name(effect.short).expect(effect.short);
                let kind = kind_from_name(effect.short).expect(effect.short);
                assert_eq!(
                    usize::from(kind.param_count()),
                    ui.param_count(),
                    "{}",
                    effect.short
                );
                assert_eq!(crate::insert_model::insert_kind(ui), kind);
            }
        }

        /// Eine Anzeige der Absenkung hat genau, wer eine meldet.
        #[test]
        fn effects_with_a_reduction_are_the_same_in_ui_and_engine() {
            for effect in EFFECTS {
                let ui = FxKind::from_name(effect.short).unwrap();
                let fx =
                    rustdaw_engine::InsertFx::new(kind_from_name(effect.short).unwrap(), 48_000.0);
                assert_eq!(
                    ui.reduction_range().is_some(),
                    fx.reduction_db().is_some(),
                    "{}",
                    effect.short
                );
            }
        }

        /// Eine Wahl der Spur für den Sidechain hat genau, wer in der Engine auf sie hört.
        #[test]
        fn effects_with_a_sidechain_are_the_same_in_ui_and_engine() {
            use rustdaw_engine::InsertKind;
            for effect in EFFECTS {
                let listens = match kind_from_name(effect.short).unwrap() {
                    InsertKind::Compressor | InsertKind::Gate => true,
                    InsertKind::Rack(kind) => kind.takes_key(),
                    _ => false,
                };
                let ui = FxKind::from_name(effect.short).unwrap();
                assert_eq!(ui.takes_key(), listens, "{}", effect.short);
            }
        }

        /// Beide Tabellen der Studio Effekte sagen dasselbe, auch was die Automation nicht sieht.
        #[test]
        fn studio_effects_have_the_same_knobs_in_both_tables() {
            use rustdaw_ui::widgets::knob::{Mapping, Unit};
            for &kind in RackKind::ALL {
                let ui = FxKind::from_name(kind.name()).unwrap();
                for (i, want) in kind.params().iter().enumerate() {
                    let got = ui.param(i).unwrap();
                    let at = format!("{} {}", kind.name(), want.name);
                    assert_eq!(got.name, want.name, "{at}");
                    assert_eq!(got.default_value(), want.default, "{at}");
                    assert_eq!(
                        ui.automatable(i),
                        !want.latency && !want.track,
                        "{at}: Automation"
                    );
                    match (want.map, got.control) {
                        (rack::Map::Toggle, Control::Toggle { .. }) => {}
                        (rack::Map::Choice(want), Control::Choice { labels, .. }) => {
                            assert_eq!(labels, want, "{at}");
                        }
                        (map, Control::Knob(knob)) => {
                            let log = knob.mapping == Mapping::Log;
                            assert_eq!(log, map == rack::Map::Log, "{at}");
                            assert_eq!((knob.min, knob.max), (want.min, want.max), "{at}");
                            let unit = match want.unit {
                                rack::Unit::None => Unit::None,
                                rack::Unit::Hz => Unit::Hz,
                                rack::Unit::Db => Unit::Db,
                                rack::Unit::Ms => Unit::Ms,
                                rack::Unit::Percent => Unit::Percent,
                            };
                            assert_eq!(knob.unit, unit, "{at}");
                        }
                        other => panic!("{at}: {other:?}"),
                    }
                }
            }
        }

        /// Das Fenster des Clippers zeichnet, was der Effekt rechnet.
        #[test]
        fn the_curve_of_the_clipper_is_the_one_of_the_effect() {
            for (input, threshold) in [(0.0, -24.0), (0.0, -6.0), (0.0, 0.0), (9.0, -6.0)] {
                for (x, want) in rustdaw_ui::clip_curve::curve(input, threshold, 9) {
                    let mut fx = RackKind::SoftClip.build(48_000.0);
                    fx.set_param(0, input);
                    fx.set_param(1, threshold);
                    let (mut l, mut r) = ([x; 512], [x; 512]);
                    fx.process(&mut l, &mut r);
                    assert!((l[511] - want).abs() < 1e-3, "{threshold} {x}: {}", l[511]);
                }
            }
        }

        /// Jedes Werkspreset hebt vor der Decke an, der Ausgang bleibt auf 0 dB.
        #[test]
        fn factory_presets_of_the_clipper_drive_the_input() {
            let ui = FxKind::from_name("Soft Clip").unwrap();
            for preset in rustdaw_ui::fx_presets::factory(ui) {
                let values = preset.resolve(ui, &[]);
                assert!(values[0] > 0.0 && values[2] == 0.0, "{}", preset.name);
            }
        }

        /// Kein Werkspreset des Clippers geht über 0 dBFS, auch nicht bei heißem Eingang.
        #[test]
        fn factory_presets_of_the_clipper_keep_the_ceiling() {
            const LEN: usize = 24_000;
            let tone = |f: f32, i: usize| (std::f32::consts::TAU * f * i as f32 / 48_000.0).sin();
            let mut seed = 7u32;
            let noise: Vec<f32> = (0..LEN)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed as f32 / u32::MAX as f32 * 2.0 - 1.0
                })
                .collect();
            // Kick und 808 auf dem Schlag, Hi-Hat in Achteln, Spitze 0 dBFS.
            let mut beat: Vec<f32> = (0..LEN)
                .map(|i| {
                    let (kick, hat) = (i as f32 / 5_000.0, (i % 6_000) as f32 / 700.0);
                    tone(55.0, i) * (-kick).exp()
                        + 0.4 * tone(46.0, i)
                        + 0.2 * noise[i] * (-hat).exp()
                })
                .collect();
            let top = beat.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            beat.iter_mut().for_each(|v| *v /= top);
            let sines = [50.0, 997.0, 10_000.0].map(|f| (0..LEN).map(|i| tone(f, i)).collect());
            let ui = FxKind::from_name("Soft Clip").unwrap();
            let presets = rustdaw_ui::fx_presets::factory(ui);
            assert!(!presets.is_empty());
            for preset in presets {
                let values = preset.resolve(ui, &[]);
                for (n, x) in [&noise, &beat].into_iter().chain(&sines).enumerate() {
                    for gain in [1.0, 2.0, 4.0] {
                        let mut fx = RackKind::SoftClip.build(48_000.0);
                        for (i, v) in values.iter().enumerate() {
                            fx.set_param(i, *v);
                        }
                        let mut l: Vec<f32> = x.iter().map(|v| v * gain).collect();
                        let mut r = l.clone();
                        fx.process(&mut l, &mut r);
                        let top = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                        assert!(top <= 1.0, "{}, Signal {n} mal {gain}: {top}", preset.name);
                    }
                }
            }
        }

        #[test]
        fn every_parameter_maps_like_its_knob() {
            for effect in EFFECTS {
                let ui = FxKind::from_name(effect.short).unwrap();
                let kind = kind_from_name(effect.short).unwrap();
                for p in 0..kind.param_count() {
                    let Some(param) = ui.param(usize::from(p)) else {
                        panic!("{} {p}", effect.short);
                    };
                    let start = param_start(kind, p);
                    assert_eq!(start, Some(param.default_value()), "{kind:?} {p}");
                    let Some(scale) = param_scale(kind, p) else {
                        continue;
                    };
                    for k in 0..=40 {
                        let frac = k as f32 / 40.0;
                        let got = scale.value(frac);
                        let want = match param.control {
                            Control::Knob(spec) => spec.from_frac(frac),
                            Control::Toggle { .. } => {
                                if frac < 0.5 {
                                    0.0
                                } else {
                                    1.0
                                }
                            }
                            Control::Choice { values, .. } => {
                                let n = values.len();
                                // Genau zwischen zwei Stufen entscheidet die Rundung.
                                let at = frac * (n - 1) as f32;
                                if (at.fract() - 0.5).abs() < 1e-3 {
                                    continue;
                                }
                                let i = at.round() as usize;
                                values[i]
                            }
                        };
                        assert!(
                            (got - want).abs() <= want.abs() * 1e-4 + 1e-3,
                            "{} {p} bei {frac}: {got} statt {want}",
                            effect.short
                        );
                    }
                }
            }
        }
    }
}
