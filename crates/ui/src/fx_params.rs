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
    /// Kompressor.
    Compressor,
    /// Chorus.
    Chorus,
    /// Flanger.
    Flanger,
    /// Phaser.
    Phaser,
    /// Sättigung.
    Saturation,
    /// Bitcrusher.
    Bitcrusher,
    /// Noise Gate.
    Gate,
    /// De Esser.
    DeEsser,
    /// Rauschunterdrückung.
    Denoise,
    /// Ein Studio Effekt, Index in [`crate::rack_fx`].
    Rack(u8),
    /// Kein Effekt, sondern der eingebaute Synth einer MIDI Spur ([`crate::instrument`]). Er liegt
    /// in keinem Insert Platz, [`FxKind::from_name`] kennt ihn deshalb nicht.
    Synth,
    /// Der Sampler einer MIDI Spur, für ihn gilt dasselbe.
    Sampler,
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
    /// Kleine Wahl aus festen Werten (Detektor, Kennlinie, Stimmen, Stufen), als Segmente.
    Choice {
        /// Beschriftung je Segment.
        labels: &'static [&'static str],
        /// Wert, den die Engine je Segment erwartet.
        values: &'static [f32],
        /// Index des Standardsegments.
        default: usize,
    },
}

impl Control {
    /// Index des Segments einer Wahl, dessen Wert `value` am nächsten liegt. Bei anderen
    /// Bedienelementen und bei nicht endlichem Wert 0.
    pub fn choice_index(&self, value: f32) -> usize {
        let Self::Choice { values, .. } = self else {
            return 0;
        };
        if !value.is_finite() {
            return 0;
        }
        values
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - value).abs().total_cmp(&(b.1 - value).abs()))
            .map_or(0, |(i, _)| i)
    }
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
            Control::Choice {
                values, default, ..
            } => values.get(default).copied().unwrap_or(0.0),
        }
    }
}

impl FxKind {
    /// Die Art zum Effektnamen im Modell ("EQ", "Comp", "Sat", "Delay", "Reverb", "Limiter",
    /// "Chorus", "Flanger", "Phaser", "Bitcrusher", "Gate", "DeEss", "Denoise" und die Studio Effekte), `None` für alle anderen Namen.
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "Denoise" => Some(Self::Denoise),
            "EQ" => Some(Self::Eq),
            "Delay" => Some(Self::Delay),
            "Reverb" => Some(Self::Reverb),
            "Limiter" => Some(Self::Limiter),
            "Comp" => Some(Self::Compressor),
            "Chorus" => Some(Self::Chorus),
            "Flanger" => Some(Self::Flanger),
            "Phaser" => Some(Self::Phaser),
            "Sat" => Some(Self::Saturation),
            "Bitcrusher" => Some(Self::Bitcrusher),
            "Gate" => Some(Self::Gate),
            "DeEss" => Some(Self::DeEsser),
            _ => crate::rack_fx::index(name).map(Self::Rack),
        }
    }

    /// Der Effektname im Modell, die Umkehrung von [`FxKind::from_name`].
    pub fn name(self) -> Option<&'static str> {
        if self == Self::Synth {
            return Some(crate::instrument::SYNTH);
        }
        if self == Self::Sampler {
            return Some(crate::instrument::SAMPLER);
        }
        crate::song::inserts::EFFECTS
            .iter()
            .map(|e| e.short)
            .find(|name| Self::from_name(name) == Some(self))
    }

    /// Voller Ausschlag der Anzeige der Absenkung in dB, `None` bei Arten, die nichts absenken.
    /// Ein Test in `app` vergleicht das mit `InsertFx::reduction_db` der Engine.
    pub fn reduction_range(self) -> Option<f32> {
        match self {
            Self::Compressor | Self::Limiter | Self::DeEsser => Some(24.0),
            Self::Denoise => Some(36.0),
            Self::Gate => Some(80.0),
            Self::Rack(i) => match crate::rack_fx::name(i)? {
                "Kanal E" | "Dyn EQ" | "Vintage" | "V Comp" | "Rider" | "Multi 4" | "MV Lift"
                | "Maxi" => Some(24.0),
                "Soft Clip" => Some(12.0),
                "NS Eins" => Some(60.0),
                _ => None,
            },
            _ => None,
        }
    }

    /// Anzahl der Parameter, wie `InsertKind::param_count` der Engine.
    pub fn param_count(self) -> usize {
        match self {
            Self::Eq => EQ_BANDS * 4,
            Self::Delay | Self::Reverb => 5,
            Self::Limiter => 2,
            Self::Compressor => COMPRESSOR.len(),
            Self::Chorus => CHORUS.len(),
            Self::Flanger => FLANGER.len(),
            Self::Phaser => PHASER.len(),
            Self::Saturation => SATURATION.len(),
            Self::Bitcrusher => BITCRUSHER.len(),
            Self::Gate => GATE.len(),
            Self::DeEsser => DEESSER.len(),
            Self::Denoise => DENOISE.len(),
            Self::Rack(i) => crate::rack_fx::params(i).len(),
            Self::Synth => crate::instrument::SYNTH_PARAMS.len(),
            Self::Sampler => crate::instrument::SAMPLER_PARAMS.len(),
        }
    }

    /// Der Parameter mit dem Engine Index `index`, `None` jenseits der Tabelle.
    pub fn param(self, index: usize) -> Option<FxParam> {
        match self {
            Self::Eq => eq_param(index),
            Self::Delay => DELAY.get(index).copied(),
            Self::Reverb => REVERB.get(index).copied(),
            Self::Limiter => LIMITER.get(index).copied(),
            Self::Compressor => COMPRESSOR.get(index).copied(),
            Self::Chorus => CHORUS.get(index).copied(),
            Self::Flanger => FLANGER.get(index).copied(),
            Self::Phaser => PHASER.get(index).copied(),
            Self::Saturation => SATURATION.get(index).copied(),
            Self::Bitcrusher => BITCRUSHER.get(index).copied(),
            Self::Gate => GATE.get(index).copied(),
            Self::DeEsser => DEESSER.get(index).copied(),
            Self::Denoise => DENOISE.get(index).copied(),
            Self::Rack(i) => crate::rack_fx::params(i).get(index).copied(),
            Self::Synth => crate::instrument::SYNTH_PARAMS.get(index).copied(),
            Self::Sampler => crate::instrument::SAMPLER_PARAMS.get(index).copied(),
        }
    }
}

impl FxParam {
    /// Der Wert zum normalisierten Anteil `frac` (0 bis 1) einer Automation Lane: bei Reglern
    /// über [`KnobSpec::from_frac`] (linear oder logarithmisch wie der Regler), bei Schaltern 0
    /// oder 1, bei einer Wahl der Wert des Segments. Dieselbe Abbildung wie in `app`
    /// (`insert_params`, `Curve::Stepped` verteilt die Stufen gleichmäßig).
    pub fn value_at(&self, frac: f32) -> f32 {
        let frac = if frac.is_finite() {
            frac.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self.control {
            Control::Knob(spec) => spec.from_frac(frac),
            Control::Toggle { .. } => f32::from(u8::from(frac >= 0.5)),
            Control::Choice { values, .. } => values
                .get(step_index(frac, values.len()))
                .copied()
                .unwrap_or(0.0),
        }
    }

    /// Der Anteil 0 bis 1 zum Wert `value` des Reglers: die Umkehrung von [`FxParam::value_at`]
    /// für die Aufnahme von Automation. Bei Reglern [`KnobSpec::to_frac`], bei Schaltern 0 oder
    /// 1 (ab 0,5 an), bei einer Wahl die Stufe des nächsten Segments.
    pub fn frac_of(&self, value: f32) -> f32 {
        match self.control {
            Control::Knob(spec) => spec.to_frac(value),
            Control::Toggle { .. } => f32::from(u8::from(value >= 0.5)),
            Control::Choice { values, .. } => {
                let last = values.len().saturating_sub(1).max(1);
                self.control.choice_index(value).min(last) as f32 / last as f32
            }
        }
    }

    /// Der Wert zu `frac` als Text mit Einheit: "1,5 kHz", "-3,0 dB", "an", "aus" oder die
    /// Beschriftung des Segments.
    pub fn value_text(&self, frac: f32) -> String {
        let frac = if frac.is_finite() {
            frac.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match self.control {
            Control::Knob(spec) => spec.format(spec.from_frac(frac)),
            Control::Toggle { .. } => if frac >= 0.5 { "an" } else { "aus" }.to_owned(),
            Control::Choice { labels, values, .. } => labels
                .get(step_index(frac, values.len()))
                .copied()
                .unwrap_or("?")
                .to_owned(),
        }
    }

    /// Der Anteil 0 bis 1 des Standardwerts, der Wert einer leeren Lane (sie zeigt den Regler).
    pub fn default_frac(&self) -> f32 {
        match self.control {
            Control::Knob(spec) => spec.to_frac(spec.default),
            Control::Toggle { default } => f32::from(u8::from(default)),
            Control::Choice {
                values, default, ..
            } => {
                let last = values.len().saturating_sub(1).max(1);
                default.min(last) as f32 / last as f32
            }
        }
    }

    /// Anzahl der Stufen bei Schalter (2) und Wahl, `None` bei einem Regler.
    pub fn steps(&self) -> Option<usize> {
        match self.control {
            Control::Knob(_) => None,
            Control::Toggle { .. } => Some(2),
            Control::Choice { values, .. } => Some(values.len().max(2)),
        }
    }
}

/// Index der Stufe von `n` gleichmäßig verteilten, zu `frac` (0 bis 1).
fn step_index(frac: f32, n: usize) -> usize {
    let last = n.saturating_sub(1);
    ((frac * last as f32).round() as usize).min(last)
}

impl FxKind {
    /// Ob der Parameter `index` automatisierbar ist, wie `ParamDescriptor::automatable` in
    /// `app` (`insert_params`): nicht die Stufenzahl des Phasers (4, 6, 8, 12 liegen nicht
    /// gleichmäßig), nicht das 2x Oversampling der Sättigung (ändert den Rechenweg) und nicht der
    /// Hörmodus des De Essers (Abhörhilfe). Die Instrumente haben noch kein Ziel für Lanes. Jenseits der Tabelle `false`.
    pub fn automatable(self, index: usize) -> bool {
        if matches!(self, Self::Synth | Self::Sampler)
            || index >= self.param_count()
            || crate::tune::stays_put(self, index)
        {
            return false;
        }
        !matches!(
            (self, index),
            (Self::Phaser, 6) | (Self::Saturation, 5) | (Self::DeEsser, 8)
        )
    }

    /// Name des Parameters für Menü und Lane: beim EQ mit dem Band ("Peak 1 Freq"), sonst die
    /// Beschriftung des Reglers. `None` jenseits der Tabelle.
    pub fn param_label(self, index: usize) -> Option<String> {
        let name = self.param(index)?.name;
        Some(match self {
            Self::Eq if index < EQ_BANDS * 3 => format!("{} {name}", eq_band_name(index / 3)),
            Self::Eq => format!("{} {}", eq_band_name(index - EQ_BANDS * 3), name),
            _ => name.to_owned(),
        })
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
pub(crate) const fn knob(name: &'static str, spec: KnobSpec) -> FxParam {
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

pub(crate) const fn percent(default: f32, max: f32) -> KnobSpec {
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

/// Ein Schalter als Tabelleneintrag.
pub(crate) const fn toggle(name: &'static str, default: bool) -> FxParam {
    FxParam {
        name,
        control: Control::Toggle { default },
    }
}

/// Eine Wahl als Tabelleneintrag.
pub(crate) const fn choice(
    name: &'static str,
    labels: &'static [&'static str],
    values: &'static [f32],
    default: usize,
) -> FxParam {
    FxParam {
        name,
        control: Control::Choice {
            labels,
            values,
            default,
        },
    }
}

/// Anteil von `-limit` bis `limit` als Prozent, mit Vorzeichen (Rückkopplung).
const fn signed(default: f32, limit: f32) -> KnobSpec {
    KnobSpec::new(-limit, limit, default, Mapping::Linear, Unit::Percent)
}

/// Kompressor: Schwelle, Verhältnis, Knie, Anstieg, Rückstellung, Ausgleich, Mischung,
/// Auto Rückstellung, Auto Ausgleich, Detektor, Hochpass im Detektor (0 aus), Kanalkopplung.
const COMPRESSOR: [FxParam; 12] = [
    knob(
        "Schwelle",
        KnobSpec::new(-80.0, 0.0, -18.0, Mapping::Linear, Unit::Db),
    ),
    knob(
        "Ratio",
        KnobSpec::new(1.0, 100.0, 2.0, Mapping::Log, Unit::None),
    ),
    knob(
        "Knie",
        KnobSpec::new(0.0, 48.0, 6.0, Mapping::Linear, Unit::Db),
    ),
    knob(
        "Attack",
        KnobSpec::new(0.01, 500.0, 10.0, Mapping::Log, Unit::Ms),
    ),
    knob(
        "Release",
        KnobSpec::new(1.0, 5000.0, 100.0, Mapping::Log, Unit::Ms),
    ),
    knob(
        "Makeup",
        KnobSpec::new(-24.0, 36.0, 0.0, Mapping::Linear, Unit::Db),
    ),
    knob("Mix", percent(1.0, 1.0)),
    toggle("Auto Release", false),
    toggle("Auto Makeup", false),
    choice("Detektor", &["Spitze", "RMS"], &[0.0, 1.0], 0),
    knob(
        "Hochpass",
        KnobSpec::new(0.0, 2000.0, 0.0, Mapping::Log, Unit::Hz),
    ),
    knob("Link", percent(1.0, 1.0)),
];

/// Chorus: Rate, Tiefe, Verzögerung, Rückkopplung, Mischung, Breite, Stimmen.
const CHORUS: [FxParam; 7] = [
    knob(
        "Rate",
        KnobSpec::new(0.05, 10.0, 0.8, Mapping::Log, Unit::Hz),
    ),
    knob("Tiefe", percent(0.5, 1.0)),
    knob(
        "Delay",
        KnobSpec::new(5.0, 30.0, 12.0, Mapping::Linear, Unit::Ms),
    ),
    knob("Feedback", signed(0.0, 0.8)),
    knob("Mix", percent(0.5, 1.0)),
    knob("Breite", percent(1.0, 1.0)),
    choice("Stimmen", &["2", "3"], &[2.0, 3.0], 1),
];

/// Flanger: Rate, Tiefe, Verzögerung, Rückkopplung, Mischung, Stereo Versatz.
const FLANGER: [FxParam; 6] = [
    knob(
        "Rate",
        KnobSpec::new(0.01, 20.0, 0.3, Mapping::Log, Unit::Hz),
    ),
    knob("Tiefe", percent(0.7, 1.0)),
    knob(
        "Delay",
        KnobSpec::new(0.2, 8.0, 2.0, Mapping::Log, Unit::Ms),
    ),
    knob("Feedback", signed(0.5, 0.95)),
    knob("Mix", percent(0.5, 1.0)),
    knob("Versatz", percent(0.5, 1.0)),
];

/// Phaser: Rate, Tiefe, Mittenfrequenz, Rückkopplung, Mischung, Stereo Versatz, Stufen.
const PHASER: [FxParam; 7] = [
    knob(
        "Rate",
        KnobSpec::new(0.01, 20.0, 0.4, Mapping::Log, Unit::Hz),
    ),
    knob("Tiefe", percent(0.7, 1.0)),
    knob(
        "Mitte",
        KnobSpec::new(100.0, 8000.0, 1000.0, Mapping::Log, Unit::Hz),
    ),
    knob("Feedback", signed(0.3, 0.95)),
    knob("Mix", percent(0.5, 1.0)),
    knob("Versatz", percent(0.5, 1.0)),
    choice("Stufen", &["4", "6", "8", "12"], &[4.0, 6.0, 8.0, 12.0], 0),
];

/// Sättigung: Kennlinie, Drive, Ausgangspegel, Mischung, Klang, 2x Oversampling.
const SATURATION: [FxParam; 6] = [
    choice(
        "Kennlinie",
        &["Weich", "Hart", "Röhre", "Faltung"],
        &[0.0, 1.0, 2.0, 3.0],
        0,
    ),
    knob(
        "Drive",
        KnobSpec::new(0.0, 40.0, 6.0, Mapping::Linear, Unit::Db),
    ),
    knob(
        "Output",
        KnobSpec::new(-24.0, 12.0, 0.0, Mapping::Linear, Unit::Db),
    ),
    knob("Mix", percent(1.0, 1.0)),
    knob(
        "Klang",
        KnobSpec::new(200.0, 20_000.0, 20_000.0, Mapping::Log, Unit::Hz),
    ),
    toggle("2x Oversampling", true),
];

/// Bitcrusher: Bittiefe, Ziel Abtastrate, Mischung.
const BITCRUSHER: [FxParam; 3] = [
    knob(
        "Bits",
        KnobSpec::new(1.0, 24.0, 8.0, Mapping::Linear, Unit::None),
    ),
    knob(
        "Rate",
        KnobSpec::new(100.0, 192_000.0, 12_000.0, Mapping::Log, Unit::Hz),
    ),
    knob("Mix", percent(1.0, 1.0)),
];

/// Rauschunterdrückung: Stärke, Höhen schonen.
const DENOISE: [FxParam; 2] = [
    knob("Stärke", percent(0.5, 1.0)),
    knob("Höhen schonen", percent(0.0, 1.0)),
];

/// Gate: Schwelle, Tiefe, Verhältnis, Anstieg, Haltezeit, Rückstellung, Hysterese, Hochpass
/// (0 aus) und Tiefpass (0 aus) im Detektor.
const GATE: [FxParam; 9] = [
    knob(
        "Schwelle",
        KnobSpec::new(-80.0, 0.0, -40.0, Mapping::Linear, Unit::Db),
    ),
    knob(
        "Tiefe",
        KnobSpec::new(0.0, 80.0, 80.0, Mapping::Linear, Unit::Db),
    ),
    knob(
        "Ratio",
        KnobSpec::new(1.0, 100.0, 100.0, Mapping::Log, Unit::None),
    ),
    knob(
        "Attack",
        KnobSpec::new(0.01, 500.0, 1.0, Mapping::Log, Unit::Ms),
    ),
    knob(
        "Hold",
        KnobSpec::new(0.0, 2000.0, 50.0, Mapping::Log, Unit::Ms),
    ),
    knob(
        "Release",
        KnobSpec::new(1.0, 5000.0, 100.0, Mapping::Log, Unit::Ms),
    ),
    knob(
        "Hysterese",
        KnobSpec::new(0.0, 24.0, 3.0, Mapping::Linear, Unit::Db),
    ),
    knob(
        "Hochpass",
        KnobSpec::new(0.0, 2000.0, 0.0, Mapping::Log, Unit::Hz),
    ),
    knob(
        "Tiefpass",
        KnobSpec::new(0.0, 20_000.0, 0.0, Mapping::Log, Unit::Hz),
    ),
];

/// De Esser: Frequenz, Güte, Detektorfilter, Schwelle, Verhältnis, Anstieg, Rückstellung,
/// Modus (Wideband oder Split) und Hörmodus.
const DEESSER: [FxParam; 9] = [
    knob(
        "Freq",
        KnobSpec::new(1000.0, 16_000.0, 6500.0, Mapping::Log, Unit::Hz),
    ),
    knob("Q", KnobSpec::new(0.3, 10.0, 2.0, Mapping::Log, Unit::None)),
    choice("Detektor", &["Band", "Hoch"], &[0.0, 1.0], 0),
    knob(
        "Schwelle",
        KnobSpec::new(-60.0, 0.0, -30.0, Mapping::Linear, Unit::Db),
    ),
    knob(
        "Ratio",
        KnobSpec::new(1.0, 100.0, 4.0, Mapping::Log, Unit::None),
    ),
    knob(
        "Attack",
        KnobSpec::new(0.01, 50.0, 0.5, Mapping::Log, Unit::Ms),
    ),
    knob(
        "Release",
        KnobSpec::new(1.0, 1000.0, 50.0, Mapping::Log, Unit::Ms),
    ),
    choice("Modus", &["Wide", "Split"], &[0.0, 1.0], 0),
    toggle("Hörmodus", false),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::knob::{Mapping, Unit};

    fn knob(kind: FxKind, index: usize) -> KnobSpec {
        match kind.param(index).expect("Parameter").control {
            Control::Knob(spec) => spec,
            other => panic!("kein Regler: {other:?}"),
        }
    }

    /// Prüft einen Regler gegen die Engine Tabelle: Bereich, Standard, Kennlinie, Einheit.
    fn check(kind: FxKind, index: usize, expect: (f32, f32, f32, Mapping, Unit)) {
        let k = knob(kind, index);
        let got = (k.min, k.max, k.default, k.mapping, k.unit);
        assert_eq!(got, expect, "{kind:?} {index}");
    }

    fn toggle_default(kind: FxKind, index: usize) -> bool {
        match kind.param(index).expect("Parameter").control {
            Control::Toggle { default } => default,
            other => panic!("kein Schalter: {other:?}"),
        }
    }

    fn choice(kind: FxKind, index: usize) -> (Vec<&'static str>, Vec<f32>, usize) {
        match kind.param(index).expect("Parameter").control {
            Control::Choice {
                labels,
                values,
                default,
            } => (labels.to_vec(), values.to_vec(), default),
            other => panic!("keine Wahl: {other:?}"),
        }
    }

    #[test]
    fn names_map_to_kinds_and_unknown_stay_none() {
        assert_eq!(FxKind::from_name("EQ"), Some(FxKind::Eq));
        assert_eq!(FxKind::from_name("Delay"), Some(FxKind::Delay));
        assert_eq!(FxKind::from_name("Reverb"), Some(FxKind::Reverb));
        assert_eq!(FxKind::from_name("Limiter"), Some(FxKind::Limiter));
        for other in ["", "eq", "comp", "gate"] {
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

    use Mapping::{Linear, Log};
    use Unit::{Db, Hz, Ms, None as NoUnit, Percent};

    const NEW_KINDS: [FxKind; 6] = [
        FxKind::Compressor,
        FxKind::Chorus,
        FxKind::Flanger,
        FxKind::Phaser,
        FxKind::Saturation,
        FxKind::Bitcrusher,
    ];

    #[test]
    fn new_names_map_to_kinds() {
        for (name, kind) in [
            ("Comp", FxKind::Compressor),
            ("Chorus", FxKind::Chorus),
            ("Flanger", FxKind::Flanger),
            ("Phaser", FxKind::Phaser),
            ("Sat", FxKind::Saturation),
            ("Bitcrusher", FxKind::Bitcrusher),
        ] {
            assert_eq!(FxKind::from_name(name), Some(kind), "{name}");
        }
    }

    #[test]
    fn new_counts_match_the_engine_table() {
        let counts = [12, 7, 6, 7, 6, 3];
        for (kind, count) in NEW_KINDS.into_iter().zip(counts) {
            assert_eq!(kind.param_count(), count, "{kind:?}");
            assert!(kind.param(count - 1).is_some());
            assert!(kind.param(count).is_none());
        }
    }

    #[test]
    fn compressor_table_matches_the_engine() {
        let k = FxKind::Compressor;
        check(k, 0, (-80.0, 0.0, -18.0, Linear, Db));
        check(k, 1, (1.0, 100.0, 2.0, Log, NoUnit));
        check(k, 2, (0.0, 48.0, 6.0, Linear, Db));
        check(k, 3, (0.01, 500.0, 10.0, Log, Ms));
        check(k, 4, (1.0, 5000.0, 100.0, Log, Ms));
        check(k, 5, (-24.0, 36.0, 0.0, Linear, Db));
        check(k, 6, (0.0, 1.0, 1.0, Linear, Percent));
        assert!(!toggle_default(k, 7), "Auto Rückstellung");
        assert!(!toggle_default(k, 8), "Auto Ausgleich");
        assert_eq!(choice(k, 9), (vec!["Spitze", "RMS"], vec![0.0, 1.0], 0));
        check(k, 10, (0.0, 2000.0, 0.0, Log, Hz));
        check(k, 11, (0.0, 1.0, 1.0, Linear, Percent));
    }

    #[test]
    fn chorus_table_matches_the_engine() {
        let k = FxKind::Chorus;
        check(k, 0, (0.05, 10.0, 0.8, Log, Hz));
        check(k, 1, (0.0, 1.0, 0.5, Linear, Percent));
        check(k, 2, (5.0, 30.0, 12.0, Linear, Ms));
        check(k, 3, (-0.8, 0.8, 0.0, Linear, Percent));
        check(k, 4, (0.0, 1.0, 0.5, Linear, Percent));
        check(k, 5, (0.0, 1.0, 1.0, Linear, Percent));
        assert_eq!(choice(k, 6), (vec!["2", "3"], vec![2.0, 3.0], 1));
    }

    #[test]
    fn flanger_table_matches_the_engine() {
        let k = FxKind::Flanger;
        check(k, 0, (0.01, 20.0, 0.3, Log, Hz));
        check(k, 1, (0.0, 1.0, 0.7, Linear, Percent));
        check(k, 2, (0.2, 8.0, 2.0, Log, Ms));
        check(k, 3, (-0.95, 0.95, 0.5, Linear, Percent));
        check(k, 4, (0.0, 1.0, 0.5, Linear, Percent));
        check(k, 5, (0.0, 1.0, 0.5, Linear, Percent));
    }

    #[test]
    fn phaser_table_matches_the_engine() {
        let k = FxKind::Phaser;
        check(k, 0, (0.01, 20.0, 0.4, Log, Hz));
        check(k, 1, (0.0, 1.0, 0.7, Linear, Percent));
        check(k, 2, (100.0, 8000.0, 1000.0, Log, Hz));
        check(k, 3, (-0.95, 0.95, 0.3, Linear, Percent));
        check(k, 4, (0.0, 1.0, 0.5, Linear, Percent));
        check(k, 5, (0.0, 1.0, 0.5, Linear, Percent));
        let stages = choice(k, 6);
        assert_eq!(
            stages,
            (vec!["4", "6", "8", "12"], vec![4.0, 6.0, 8.0, 12.0], 0)
        );
    }

    #[test]
    fn saturation_table_matches_the_engine() {
        let k = FxKind::Saturation;
        let mode = choice(k, 0);
        assert_eq!(
            mode,
            (
                vec!["Weich", "Hart", "Röhre", "Faltung"],
                vec![0.0, 1.0, 2.0, 3.0],
                0
            )
        );
        check(k, 1, (0.0, 40.0, 6.0, Linear, Db));
        check(k, 2, (-24.0, 12.0, 0.0, Linear, Db));
        check(k, 3, (0.0, 1.0, 1.0, Linear, Percent));
        check(k, 4, (200.0, 20_000.0, 20_000.0, Log, Hz));
        assert!(toggle_default(k, 5), "Oversampling startet an");
    }

    #[test]
    fn bitcrusher_table_matches_the_engine() {
        let k = FxKind::Bitcrusher;
        check(k, 0, (1.0, 24.0, 8.0, Linear, NoUnit));
        check(k, 1, (100.0, 192_000.0, 12_000.0, Log, Hz));
        check(k, 2, (0.0, 1.0, 1.0, Linear, Percent));
    }

    #[test]
    fn new_defaults_lie_inside_their_ranges() {
        for kind in NEW_KINDS {
            for i in 0..kind.param_count() {
                let p = kind.param(i).expect("Parameter");
                assert!(!p.name.is_empty(), "{kind:?} {i}");
                match p.control {
                    Control::Knob(s) => assert!(
                        s.min < s.max && (s.min..=s.max).contains(&s.default),
                        "{kind:?} {i}"
                    ),
                    Control::Choice {
                        labels,
                        values,
                        default,
                    } => {
                        assert_eq!(labels.len(), values.len(), "{kind:?} {i}");
                        assert!(default < values.len(), "{kind:?} {i}");
                    }
                    Control::Toggle { .. } => {}
                }
            }
        }
    }

    #[test]
    fn choice_index_picks_the_nearest_value() {
        let stages = FxKind::Phaser.param(6).expect("Stufen").control;
        assert_eq!(stages.choice_index(4.0), 0);
        assert_eq!(stages.choice_index(12.0), 3);
        assert_eq!(stages.choice_index(7.2), 2);
        assert_eq!(stages.choice_index(100.0), 3);
        assert_eq!(stages.choice_index(f32::NAN), 0);
        let knob = FxKind::Delay.param(0).expect("Zeit").control;
        assert_eq!(knob.choice_index(500.0), 0, "kein Choice");
    }

    #[test]
    fn gate_and_deesser_names_and_counts() {
        assert_eq!(FxKind::from_name("Gate"), Some(FxKind::Gate));
        assert_eq!(FxKind::from_name("DeEss"), Some(FxKind::DeEsser));
        for kind in [FxKind::Gate, FxKind::DeEsser] {
            assert_eq!(kind.param_count(), 9, "{kind:?}");
            assert!(kind.param(8).is_some());
            assert!(kind.param(9).is_none());
        }
    }

    #[test]
    fn gate_table_matches_the_engine() {
        let k = FxKind::Gate;
        check(k, 0, (-80.0, 0.0, -40.0, Linear, Db));
        check(k, 1, (0.0, 80.0, 80.0, Linear, Db));
        check(k, 2, (1.0, 100.0, 100.0, Log, NoUnit));
        check(k, 3, (0.01, 500.0, 1.0, Log, Ms));
        check(k, 4, (0.0, 2000.0, 50.0, Log, Ms));
        check(k, 5, (1.0, 5000.0, 100.0, Log, Ms));
        check(k, 6, (0.0, 24.0, 3.0, Linear, Db));
        check(k, 7, (0.0, 2000.0, 0.0, Log, Hz));
        check(k, 8, (0.0, 20_000.0, 0.0, Log, Hz));
    }

    #[test]
    fn deesser_table_matches_the_engine() {
        let k = FxKind::DeEsser;
        check(k, 0, (1000.0, 16_000.0, 6500.0, Log, Hz));
        check(k, 1, (0.3, 10.0, 2.0, Log, NoUnit));
        assert_eq!(choice(k, 2), (vec!["Band", "Hoch"], vec![0.0, 1.0], 0));
        check(k, 3, (-60.0, 0.0, -30.0, Linear, Db));
        check(k, 4, (1.0, 100.0, 4.0, Log, NoUnit));
        check(k, 5, (0.01, 50.0, 0.5, Log, Ms));
        check(k, 6, (1.0, 1000.0, 50.0, Log, Ms));
        assert_eq!(choice(k, 7), (vec!["Wide", "Split"], vec![0.0, 1.0], 0));
        assert!(!toggle_default(k, 8), "Hörmodus startet aus");
    }

    #[test]
    fn denoise_name_count_and_table_match_the_engine() {
        assert_eq!(FxKind::from_name("Denoise"), Some(FxKind::Denoise));
        let k = FxKind::Denoise;
        assert_eq!(k.param_count(), 2);
        assert!(k.param(1).is_some());
        assert!(k.param(2).is_none());
        assert_eq!(k.param(0).expect("Stärke").name, "Stärke");
        check(k, 0, (0.0, 1.0, 0.5, Linear, Percent));
        check(k, 1, (0.0, 1.0, 0.0, Linear, Percent));
    }

    #[test]
    fn exactly_three_params_are_not_automatable() {
        let kinds = [
            FxKind::Eq,
            FxKind::Delay,
            FxKind::Reverb,
            FxKind::Limiter,
            FxKind::Compressor,
            FxKind::Chorus,
            FxKind::Flanger,
            FxKind::Phaser,
            FxKind::Saturation,
            FxKind::Bitcrusher,
            FxKind::Gate,
            FxKind::DeEsser,
            FxKind::Denoise,
        ];
        let mut fixed = Vec::new();
        for kind in kinds {
            for i in 0..kind.param_count() {
                if !kind.automatable(i) {
                    fixed.push((kind, i));
                }
            }
            assert!(!kind.automatable(kind.param_count()), "{kind:?} jenseits");
        }
        assert_eq!(
            fixed,
            [
                (FxKind::Phaser, 6),
                (FxKind::Saturation, 5),
                (FxKind::DeEsser, 8)
            ]
        );
    }

    #[test]
    fn lane_values_map_like_the_engine_table() {
        // Regler: log (Compressor Attack 0,01 bis 500 ms), Mitte des Bereichs im Logarithmus.
        let attack = FxKind::Compressor.param(3).expect("Attack");
        assert!((attack.value_at(0.0) - 0.01).abs() < 1e-5);
        assert!((attack.value_at(1.0) - 500.0).abs() < 1e-2);
        let mid = (0.01_f32 * 500.0).sqrt();
        assert!((attack.value_at(0.5) - mid).abs() < 1e-2);
        // Schalter und Wahl: gleichmäßige Stufen.
        let toggle = FxKind::Compressor.param(7).expect("Auto Release");
        assert_eq!((toggle.value_at(0.49), toggle.value_at(0.5)), (0.0, 1.0));
        assert_eq!(toggle.steps(), Some(2));
        let kennlinie = FxKind::Saturation.param(0).expect("Kennlinie");
        assert_eq!(kennlinie.steps(), Some(4));
        let values: Vec<f32> = [0.0, 0.34, 0.67, 1.0]
            .iter()
            .map(|&f| kennlinie.value_at(f))
            .collect();
        assert_eq!(values, [0.0, 1.0, 2.0, 3.0]);
        assert!(FxKind::Delay.param(0).expect("Zeit").steps().is_none());
        // Standard als Anteil: Delay Rückkopplung 0,35 von 0 bis 0,95.
        let fb = FxKind::Delay.param(1).expect("Feedback");
        assert!((fb.default_frac() - 0.35 / 0.95).abs() < 1e-5);
        assert_eq!(toggle.value_at(f32::NAN), 0.0);
    }

    #[test]
    fn frac_of_is_the_inverse_of_value_at() {
        let attack = FxKind::Compressor.param(3).expect("Attack");
        for frac in [0.0, 0.2, 0.5, 0.9, 1.0] {
            let back = attack.frac_of(attack.value_at(frac));
            assert!((back - frac).abs() < 1e-3, "{frac} -> {back}");
        }
        let toggle = FxKind::Compressor.param(7).expect("Auto Release");
        assert_eq!((toggle.frac_of(0.0), toggle.frac_of(1.0)), (0.0, 1.0));
        let kennlinie = FxKind::Saturation.param(0).expect("Kennlinie");
        for step in 0..4 {
            let value = kennlinie.value_at(step as f32 / 3.0);
            assert!((kennlinie.frac_of(value) - step as f32 / 3.0).abs() < 1e-6);
        }
    }
}
