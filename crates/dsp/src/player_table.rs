//! Reglertabelle des Samplers (ADR 0077).
//!
//! Fuer sie gilt dasselbe wie fuer [`crate::synth_table`]: das Projekt speichert die Werte in dieser
//! Reihenfolge, Namen und Bereiche aendern sich nie, Neues kommt hinten an.

use crate::envelope::AdsrParams;
use crate::rack::{Param, Unit};
use crate::sample_player::{PlayMode, PlayerParams};
use crate::svf::FilterMode;
use crate::voices::VoiceMode;

const MODE: usize = 0;
const ROOT: usize = 1;
const TUNE: usize = 2;
const START: usize = 3;
const END: usize = 4;
const LOOP_START: usize = 5;
const LOOP_FADE: usize = 6;
const VOICES: usize = 7;
const GLIDE: usize = 8;
const ATTACK: usize = 9;
const DECAY: usize = 10;
const SUSTAIN: usize = 11;
const RELEASE: usize = 12;
const FILTER: usize = 13;
const CUTOFF: usize = 14;
const RESONANCE: usize = 15;
const DRIVE: usize = 16;
const VELOCITY: usize = 17;
const LEVEL: usize = 18;

/// Regler des Samplers, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 19] = [
    Param::choice("Abspielen", &["One Shot", "Gehalten", "Loop"], 0),
    // MIDI Note, bei der die Datei wie aufgenommen klingt.
    Param::linear("Grundton", (0.0, 127.0), 60.0, Unit::None),
    // In Cent.
    Param::linear("Feinstimmung", (-100.0, 100.0), 0.0, Unit::None),
    // Stellen sind Anteile der ganzen Datei.
    Param::percent("Anfang", 0.0),
    Param::percent("Ende", 1.0),
    Param::percent("Loop Anfang", 0.0),
    Param::linear("Loop Blende", (0.0, 500.0), 20.0, Unit::Ms),
    Param::choice("Stimmen", &["Poly", "Mono", "Legato"], 0),
    Param::linear("Gleiten", (0.0, 1_000.0), 0.0, Unit::Ms),
    Param::log("Attack", (0.1, 10_000.0), 0.5, Unit::Ms),
    Param::log("Decay", (1.0, 20_000.0), 1_000.0, Unit::Ms),
    Param::percent("Sustain", 1.0),
    Param::log("Release", (1.0, 20_000.0), 50.0, Unit::Ms),
    Param::choice("Filtertyp", &["Tief", "Hoch", "Band"], 0),
    Param::log("Cutoff", (20.0, 20_000.0), 20_000.0, Unit::Hz),
    Param::percent("Resonanz", 0.0),
    Param::percent("Drive", 0.0),
    Param::percent("Dynamik", 0.5),
    Param::linear("Lautstärke", (-36.0, 12.0), 0.0, Unit::Db),
];

/// Die Klangparameter zu den Werten in der Reihenfolge von [`PARAMS`], wie
/// [`crate::synth_table::synth_params`].
#[must_use]
pub fn player_params(values: &[f32]) -> PlayerParams {
    let value = |i: usize| -> f32 {
        let Some(param) = PARAMS.get(i) else {
            return 0.0;
        };
        let given = values.get(i).and_then(|v| param.accept(*v));
        given.unwrap_or(param.default)
    };
    let step = |i: usize| value(i) as usize;
    let seconds = |i: usize| value(i) / 1000.0;
    PlayerParams {
        mode: match step(MODE) {
            0 => PlayMode::OneShot,
            1 => PlayMode::Held,
            _ => PlayMode::Loop,
        },
        root: value(ROOT).round() as u8,
        tune_cents: value(TUNE),
        start: value(START),
        end: value(END),
        loop_start: value(LOOP_START),
        loop_fade_seconds: seconds(LOOP_FADE),
        voice_mode: match step(VOICES) {
            0 => VoiceMode::Poly,
            1 => VoiceMode::Mono,
            _ => VoiceMode::Legato,
        },
        glide_seconds: seconds(GLIDE),
        amp_env: AdsrParams {
            attack: seconds(ATTACK),
            decay: seconds(DECAY),
            sustain: value(SUSTAIN),
            release: seconds(RELEASE),
        },
        filter_mode: match step(FILTER) {
            0 => FilterMode::LowPass,
            1 => FilterMode::HighPass,
            _ => FilterMode::BandPass,
        },
        cutoff_hz: value(CUTOFF),
        resonance: value(RESONANCE),
        drive: value(DRIVE),
        velocity_amount: value(VELOCITY),
        gain: 10.0f32.powf(value(LEVEL) / 20.0),
    }
}

#[cfg(test)]
mod tests;
