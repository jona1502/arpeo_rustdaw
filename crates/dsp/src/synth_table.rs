//! Reglertabelle des eingebauten Synths (ADR 0077).
//!
//! Das Projekt speichert die Werte je Spur in dieser Reihenfolge. Namen, Reihenfolge und Bereiche
//! aendern sich deshalb nie, neue Regler kommen hinten an und klingen in ihrer Vorgabe wie zuvor.
//! Die Vorgaben ergeben genau den Klang, den der Synth ohne eigene Werte immer hatte.

use crate::envelope::AdsrParams;
use crate::lfo::LfoShape;
use crate::osc::Waveform;
use crate::rack::{Param, Unit};
use crate::svf::FilterMode;
use crate::synth::SynthParams;
use crate::voices::{StealPolicy, VoiceMode};

const OSC1: usize = 0;
const OSC2: usize = 1;
const MIX: usize = 2;
const SEMITONES: usize = 3;
const DETUNE: usize = 4;
const PULSE: usize = 5;
const WIDTH: usize = 6;
const FILTER: usize = 7;
const CUTOFF: usize = 8;
const RESONANCE: usize = 9;
const FILTER_ENV: usize = 10;
const FILTER_ADSR: usize = 11;
const AMP_ADSR: usize = 15;
const LFO_SHAPE: usize = 19;
const LFO_RATE: usize = 20;
const LFO_PITCH: usize = 21;
const LFO_FILTER: usize = 22;
const VOICES: usize = 23;
const GLIDE: usize = 24;
const PUNCH: usize = 25;
const PUNCH_TIME: usize = 26;
const DRIVE: usize = 27;
const VELOCITY: usize = 28;
const LEVEL: usize = 29;

const WAVES: &[&str] = &["Sinus", "Dreieck", "Säge", "Rechteck"];

/// Pegel bei 0 dB.
const GAIN: f32 = 0.25;

/// Regler des Synths, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 30] = [
    Param::choice("Osz 1", WAVES, 1),
    Param::choice("Osz 2", WAVES, 0),
    // Anteil von Oszillator 2.
    Param::percent("Mischung", 0.25),
    Param::linear("Halbtöne", (-24.0, 24.0), 12.0, Unit::None),
    Param::linear("Verstimmung", (-100.0, 100.0), 0.0, Unit::None),
    Param::linear("Pulsbreite", (0.05, 0.95), 0.5, Unit::Percent),
    Param::percent("Breite", 0.0),
    Param::choice("Filtertyp", &["Tief", "Hoch", "Band"], 0),
    Param::log("Cutoff", (20.0, 20_000.0), 6_000.0, Unit::Hz),
    Param::percent("Resonanz", 0.1),
    // In Oktaven.
    Param::linear("Hüllkurve", (-8.0, 8.0), 0.0, Unit::None),
    Param::log("F Attack", (1.0, 10_000.0), 5.0, Unit::Ms),
    Param::log("F Decay", (1.0, 20_000.0), 300.0, Unit::Ms),
    Param::percent("F Sustain", 0.3),
    Param::log("F Release", (1.0, 20_000.0), 200.0, Unit::Ms),
    Param::log("Attack", (1.0, 10_000.0), 3.0, Unit::Ms),
    Param::log("Decay", (1.0, 20_000.0), 250.0, Unit::Ms),
    Param::percent("Sustain", 0.7),
    Param::log("Release", (1.0, 20_000.0), 150.0, Unit::Ms),
    Param::choice(
        "LFO Form",
        &["Sinus", "Dreieck", "Säge", "Rechteck", "Zufall"],
        0,
    ),
    Param::log("LFO Tempo", (0.05, 30.0), 5.0, Unit::Hz),
    // In Cent.
    Param::linear("LFO Tonhöhe", (0.0, 200.0), 0.0, Unit::None),
    // In Oktaven.
    Param::linear("LFO Filter", (0.0, 4.0), 0.0, Unit::None),
    Param::choice("Stimmen", &["Poly", "Mono", "Legato"], 0),
    Param::linear("Gleiten", (0.0, 1_000.0), 0.0, Unit::Ms),
    // In Halbtoenen.
    Param::linear("Punch", (0.0, 48.0), 0.0, Unit::None),
    Param::log("Punch Zeit", (5.0, 1_000.0), 50.0, Unit::Ms),
    Param::percent("Drive", 0.0),
    Param::percent("Dynamik", 0.7),
    Param::linear("Lautstärke", (-36.0, 12.0), 0.0, Unit::Db),
];

/// Die Klangparameter zu den Werten in der Reihenfolge von [`PARAMS`]. Was fehlt oder nicht
/// endlich ist, gilt als Vorgabe, zu grosse und zu kleine Werte landen am Rand.
#[must_use]
pub fn synth_params(values: &[f32]) -> SynthParams {
    let value = |i: usize| -> f32 {
        let Some(param) = PARAMS.get(i) else {
            return 0.0;
        };
        let given = values.get(i).and_then(|v| param.accept(*v));
        given.unwrap_or(param.default)
    };
    // `accept` hat eine Wahl schon auf ihre Stufe gerundet.
    let step = |i: usize| value(i) as usize;
    let wave = |i: usize| match step(i) {
        0 => Waveform::Sine,
        1 => Waveform::Triangle,
        2 => Waveform::Saw,
        _ => Waveform::Square,
    };
    let seconds = |i: usize| value(i) / 1000.0;
    let adsr = |at: usize| AdsrParams {
        attack: seconds(at),
        decay: seconds(at + 1),
        sustain: value(at + 2),
        release: seconds(at + 3),
    };
    let level = value(LEVEL);
    SynthParams {
        osc1_wave: wave(OSC1),
        osc2_wave: wave(OSC2),
        pulse_width: value(PULSE),
        osc2_detune_cents: value(DETUNE),
        osc2_semitones: value(SEMITONES).round(),
        osc_mix: value(MIX),
        filter_mode: match step(FILTER) {
            0 => FilterMode::LowPass,
            1 => FilterMode::HighPass,
            _ => FilterMode::BandPass,
        },
        cutoff_hz: value(CUTOFF),
        resonance: value(RESONANCE),
        filter_env_amount: value(FILTER_ENV),
        amp_env: adsr(AMP_ADSR),
        filter_env: adsr(FILTER_ADSR),
        lfo_shape: match step(LFO_SHAPE) {
            0 => LfoShape::Sine,
            1 => LfoShape::Triangle,
            2 => LfoShape::Saw,
            3 => LfoShape::Square,
            _ => LfoShape::SampleHold,
        },
        lfo_rate_hz: value(LFO_RATE),
        lfo_to_pitch: value(LFO_PITCH) / 100.0,
        lfo_to_cutoff: value(LFO_FILTER),
        velocity_amount: value(VELOCITY),
        // Bei 0 dB ohne Umweg ueber die Potenz, der Klang bleibt so bitgleich.
        gain: if level == 0.0 {
            GAIN
        } else {
            GAIN * 10.0f32.powf(level / 20.0)
        },
        // Mittig, damit Pan und Pegel der Spur allein bestimmen, wo und wie laut es klingt.
        stereo_spread: 0.0,
        voice_mode: match step(VOICES) {
            0 => VoiceMode::Poly,
            1 => VoiceMode::Mono,
            _ => VoiceMode::Legato,
        },
        steal_policy: StealPolicy::Oldest,
        width: value(WIDTH),
        glide_seconds: seconds(GLIDE),
        punch_semitones: value(PUNCH),
        punch_seconds: seconds(PUNCH_TIME),
        drive: value(DRIVE),
    }
}

#[cfg(test)]
mod tests;
