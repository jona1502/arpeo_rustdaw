//! DAW Seite des Plugin Prozesses (ADR 0023, Stufe 2).
//!
//! Stub bis zum nächsten Commit.

use std::path::PathBuf;
use std::process::ExitStatus;
use std::time::Duration;

use crate::control::ParamInfo;
#[cfg(test)]
use crate::shm::MAX_FRAMES;

/// Name des Host Programms.
pub const HOST_BIN: &str = "rustdaw-plugin-host";
/// Standard Frist für den Start.
pub const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
/// Standard Frist für eine Antwort auf dem Steuerkanal.
pub const DEFAULT_REPLY_TIMEOUT: Duration = Duration::from_secs(2);

/// Wie der Host gestartet wird.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCommand {
    pub program: PathBuf,
}

impl HostCommand {
    /// Ein bestimmtes Programm.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }
}

/// Was der Host laden soll und wie.
#[derive(Clone, Debug, PartialEq)]
pub struct HostConfig {
    pub plugin: PathBuf,
    pub id: String,
    pub sample_rate: f64,
    pub max_frames: u32,
    pub startup_timeout: Duration,
    pub reply_timeout: Duration,
}

impl HostConfig {
    /// Konfiguration mit den Standard Fristen.
    pub fn new(plugin: impl Into<PathBuf>, id: &str, sample_rate: f64, max_frames: u32) -> Self {
        Self {
            plugin: plugin.into(),
            id: id.to_owned(),
            sample_rate,
            max_frames,
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            reply_timeout: DEFAULT_REPLY_TIMEOUT,
        }
    }
}

/// Fehler beim Start oder auf dem Steuerkanal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    Invalid(String),
    Spawn(String),
    Unsupported(String),
    Failed(String),
    Exited,
    Timeout,
    Protocol(String),
}

/// Stub.
pub fn spawn(
    _command: &HostCommand,
    _config: &HostConfig,
) -> Result<(PluginControl, PluginAudio), HostError> {
    Err(HostError::Spawn("noch nicht umgesetzt".into()))
}

/// Hälfte für alles außerhalb des Audio Threads.
pub struct PluginControl {
    _stub: (),
}

impl PluginControl {
    /// Stub.
    pub fn pid(&self) -> u32 {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn is_dead(&self) -> bool {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn misses(&self) -> u64 {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn startup_latency(&self) -> u32 {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn latency(&mut self) -> Result<u32, HostError> {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn params(&mut self) -> Result<Vec<ParamInfo>, HostError> {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn set_param(&mut self, _id: u32, _value: f64) -> Result<(), HostError> {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn shutdown(self) -> Option<ExitStatus> {
        unimplemented!("nächster Commit")
    }
}

/// Warum ein Block trocken blieb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DryReason {
    Dead,
    DeadlineMissed,
    Busy,
    PluginError,
    BadBlock,
}

/// Ergebnis von [`PluginAudio::process`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processed {
    Wet,
    Dry(DryReason),
}

/// Zeiten eines verarbeiteten Blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockTiming {
    pub wake: Duration,
    pub round_trip: Duration,
}

/// Hälfte für den Audio Thread.
pub struct PluginAudio {
    _stub: (),
}

impl PluginAudio {
    /// Stub.
    pub fn max_frames(&self) -> usize {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn is_dead(&self) -> bool {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn misses(&self) -> u64 {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn last_timing(&self) -> Option<BlockTiming> {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn process(
        &mut self,
        _input: [&[f32]; 2],
        _output: [&mut [f32]; 2],
        _timeout: Duration,
    ) -> Processed {
        unimplemented!("nächster Commit")
    }
}

#[allow(dead_code)]
fn dry(_input: [&[f32]; 2], _output: [&mut [f32]; 2], reason: DryReason) -> Processed {
    Processed::Dry(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn invalid_configs_start_nothing() {
        let cmd = HostCommand::new("/gibt/es/nicht");
        for config in [
            HostConfig::new("/p/x.clap", "x", f64::NAN, 128),
            HostConfig::new("/p/x.clap", "x", 48_000.0, 0),
            HostConfig::new("/p/x.clap", "x", 48_000.0, MAX_FRAMES + 1),
        ] {
            assert!(matches!(spawn(&cmd, &config), Err(HostError::Invalid(_))));
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_missing_host_program_is_a_spawn_error() {
        let cmd = HostCommand::new("/gibt/es/nicht/rustdaw-plugin-host");
        let got = spawn(&cmd, &HostConfig::new("/p/x.clap", "x", 48_000.0, 128));
        assert!(matches!(got, Err(HostError::Spawn(_))), "{:?}", got.err());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dry_copies_and_pads_with_silence() {
        let (l, r) = ([1.0, 2.0], [3.0, 4.0]);
        let (mut ol, mut or) = ([9.0; 2], [9.0; 3]);
        let got = dry([&l, &r], [&mut ol, &mut or], DryReason::Dead);
        assert_eq!(got, Processed::Dry(DryReason::Dead));
        assert_eq!((ol, or), ([1.0, 2.0], [3.0, 4.0, 0.0]));
    }
}
