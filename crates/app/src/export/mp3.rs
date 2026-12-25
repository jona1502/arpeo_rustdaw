//! MP3 über ein Programm auf dem Rechner (ADR 0054). Noch ohne Wirkung.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use rustdaw_io::AudioBuffer;

/// Ein gefundenes Programm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encoder {
    program: PathBuf,
}

impl Encoder {
    /// Sucht in den Ordnern von `path`.
    pub fn find(path: &OsStr) -> Option<Self> {
        let _ = path;
        None
    }

    /// Schreibt `buffer` als MP3 nach `out`.
    pub fn encode(
        &self,
        buffer: &AudioBuffer,
        kbit: u32,
        out: &Path,
        report: &dyn Fn(f32) -> bool,
    ) -> Result<(), String> {
        let _ = (&self.program, buffer, kbit, out, report);
        Err("MP3 geht noch nicht".to_owned())
    }
}

#[cfg(all(test, unix))]
#[path = "mp3_tests.rs"]
mod tests;
