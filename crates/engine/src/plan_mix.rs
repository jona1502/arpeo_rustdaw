//! Live Werte der Plan Spuren (ADR 0019, Nachtrag "Live Mixer der Plan Spuren").
//!
//! Pegel, Pan, Mute und Solo einer Plan Spur kommen als Startwerte mit dem Plan. Der Befehl
//! `Command::SetPlanTrack` aendert sie live, ohne neuen Plan, mit den Rampen aus
//! `PARAM_RAMP_MS`.

/// Plan Spuren mit eigenem Fader und Meter. Spuren ab diesem Index spielen mit den festen
/// Werten ihres Plans, ohne Rampe und ohne Meter.
pub const PLAN_MIX_TRACKS: usize = 64;

/// Ein Live Wert fuer eine Plan Spur, siehe `Command::SetPlanTrack`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PlanTrackValue {
    /// Pegel linear, begrenzt auf `0..=MAX_TRACK_GAIN`. Nicht endlich wird ignoriert.
    Gain(f32),
    /// Pan von -1.0 links bis 1.0 rechts. Nicht endlich wird ignoriert.
    Pan(f32),
    /// Stumm.
    Mute(bool),
    /// Solo.
    Solo(bool),
}
