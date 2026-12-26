//! Der Plugin Prozess auf Systemen, auf denen Arpeo noch keine fremden Plugins lädt (ADR 0078).
//!
//! Dieselbe Schnittstelle wie `client.rs`, damit die app überall dieselbe bleibt. [`spawn`]
//! scheitert immer, deshalb kann es [`PluginControl`] und [`PluginAudio`] hier nie geben: beide
//! enthalten [`Infallible`], und ihre Funktionen haben keinen Rumpf, der je laufen könnte.

use std::convert::Infallible;
use std::process::ExitStatus;
use std::time::Duration;

pub use crate::client_types::*;
use crate::control::{Caps, ParamInfo, Status};

/// Die Meldung an den Nutzer.
pub(crate) const OFF: &str = "fremde Plugins laufen bisher nur unter Linux";

/// Startet nichts und meldet [`HostError::Unsupported`].
pub fn spawn(
    _command: &HostCommand,
    _config: &HostConfig,
) -> Result<(PluginControl, PluginAudio), HostError> {
    Err(HostError::Unsupported(OFF.to_owned()))
}

/// Hälfte für alles außerhalb des Audio Threads.
pub struct PluginControl(Infallible);

impl PluginControl {
    /// Wie unter Linux.
    pub fn audio(&self) -> PluginAudio {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn caps(&self) -> Caps {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn audio_thread(&self) -> Option<u32> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn status(&mut self) -> Result<Status, HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn save_state(&mut self) -> Result<Vec<u8>, HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn load_state(&mut self, _data: &[u8]) -> Result<(), HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn open_gui(&mut self, _title: &str) -> Result<(), HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn close_gui(&mut self) -> Result<(), HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn pid(&self) -> u32 {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn is_dead(&self) -> bool {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn misses(&self) -> u64 {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn startup_latency(&self) -> u32 {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn latency(&mut self) -> Result<u32, HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn params(&mut self) -> Result<Vec<ParamInfo>, HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn presets(&mut self) -> Result<Vec<String>, HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn load_preset(&mut self, _index: usize) -> Result<(), HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn set_param(&mut self, _id: u32, _value: f64) -> Result<(), HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn connect(&mut self, _side: bool, _outputs: bool) -> Result<(), HostError> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn shutdown(self) -> Option<ExitStatus> {
        match self.0 {}
    }
}

/// Hälfte für den Audio Thread.
pub struct PluginAudio(Infallible);

impl PluginAudio {
    /// Wie unter Linux.
    pub fn max_frames(&self) -> usize {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn is_dead(&self) -> bool {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn misses(&self) -> u64 {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn last_timing(&self) -> Option<BlockTiming> {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn note(&mut self, _note: Note) {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn control(&mut self, _control: Control) {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn all_notes_off(&mut self) {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn automate(&mut self, _id: u32, _value: f32) -> bool {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn set_transport(&mut self, _transport: Transport) {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn process(
        &mut self,
        _input: [&[f32]; 2],
        _output: [&mut [f32]; 2],
        _timeout: Duration,
    ) -> Processed {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn process_keyed(
        &mut self,
        _input: [&[f32]; 2],
        _key: Option<[&[f32]; 2]>,
        _output: [&mut [f32]; 2],
        _timeout: Duration,
    ) -> Processed {
        match self.0 {}
    }

    /// Wie unter Linux.
    pub fn extra(&self, _output: usize, _left: &mut [f32], _right: &mut [f32]) -> bool {
        match self.0 {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_reports_that_plugins_are_off() {
        let config = HostConfig::new("x.clap", "x", 48_000.0, 128);
        let got = spawn(&HostCommand::locate(), &config);
        assert!(matches!(got, Err(HostError::Unsupported(_))));
    }
}
