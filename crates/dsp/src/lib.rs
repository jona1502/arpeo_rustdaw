//! Filter, Huellkurven, Oszillatoren, Effekte und Instrumente.

/// Biquad Filter nach dem RBJ Cookbook, mono und stereo.
pub mod biquad;
/// Gemeinsame Schnittstelle `Effect` fuer Stereo Effekte.
pub mod effect;
/// Parametrischer Equalizer aus fuenf Biquad Baendern.
pub mod eq;
/// Pegelregler in dB mit geglaettetem Uebergang.
pub mod gain;
/// Klangquellen, vorab in Puffer gerechnet.
pub mod envelope;
pub mod lfo;
pub mod osc;
pub mod samples;
/// Absicherung gegen NaN, inf und Denormale.
pub mod sanitize;

#[cfg(test)]
mod testutil;
pub mod svf;
pub mod synth;
pub mod voices;
