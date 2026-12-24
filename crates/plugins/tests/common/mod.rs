//! Gemeinsames für die Tests mit dem echten Host Prozess und den Test Plugins aus
//! `examples/test_plugins.rs`.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use rustdaw_plugins::client::{HostCommand, HostConfig, PluginAudio, PluginControl, spawn};

pub const GAIN_ID: &str = "org.rustdaw.test.gain";
pub const MONO_ID: &str = "org.rustdaw.test.mono";
pub const SYNTH_ID: &str = "org.rustdaw.test.synth";
pub const GAIN: u32 = 1;
pub const SLEEP: u32 = 2;
pub const LATENCY: u32 = 64;

pub fn host() -> HostCommand {
    HostCommand::new(env!("CARGO_BIN_EXE_rustdaw-plugin-host"))
}

/// Die Test Plugins, gebaut von `cargo test` als Beispiel. Cargo legt Beispiele unter
/// `target/<profil>/examples` ab, neben den Programmen wie dem Host.
pub fn test_plugins() -> PathBuf {
    let path = Path::new(env!("CARGO_BIN_EXE_rustdaw-plugin-host"))
        .parent()
        .unwrap()
        .join("examples/libtest_plugins.so");
    assert!(
        path.is_file(),
        "{} fehlt, erst `cargo build -p rustdaw-plugins --examples` (macht `cargo test` mit)",
        path.display()
    );
    path
}

pub fn start(id: &str, max_frames: u32) -> (PluginControl, PluginAudio) {
    spawn(
        &host(),
        &HostConfig::new(test_plugins(), id, 48_000.0, max_frames),
    )
    .unwrap()
}

/// Ein Stereo Block mit unterschiedlichen Werten je Kanal und Frame.
pub fn ramp(frames: usize) -> (Vec<f32>, Vec<f32>) {
    let left = (0..frames).map(|i| i as f32 / frames as f32).collect();
    let right = (0..frames).map(|i| -(i as f32) / frames as f32).collect();
    (left, right)
}
