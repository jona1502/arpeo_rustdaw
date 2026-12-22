//! FLAC Dateien schreiben (ADR 0054, Nachtrag): ein kleiner eigener Encoder, 16 und 24 Bit.
//!
//! Nach RFC 9639, nur der Teil, den wir brauchen: feste Blockgröße [`BLOCK`], je Kanal ein
//! Subframe konstant, unkodiert oder mit festem Vorhersager (Ordnung 0 bis 4) und Rice
//! kodiertem Rest, bei Stereo die kürzeste der vier Kanalaufteilungen. `STREAMINFO` trägt die
//! MD5 Summe der Samples, jeder Rahmen seine Prüfsummen. Geschrieben wird Block für Block, der
//! Kopf wird am Ende nachgetragen.

use std::io::{self, Seek, Write};
use std::path::Path;

use crate::AudioBuffer;
use crate::write::{WriteError, WriteOptions};

/// Frames je Rahmen, der letzte darf kürzer sein.
const BLOCK: usize = 4096;

/// Auflösung einer FLAC Datei.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlacDepth {
    /// 16 Bit.
    Bits16,
    /// 24 Bit.
    Bits24,
}

/// Schreibt `buffer` als Stereo FLAC, atomar wie [`crate::write_wav`]. Quantisiert und dithert
/// genau wie das WAV Format gleicher Auflösung, beide Dateien tragen also dieselben Samples.
pub fn write_flac(
    _path: impl AsRef<Path>,
    _buffer: &AudioBuffer,
    _depth: FlacDepth,
    _options: &WriteOptions,
) -> Result<(), WriteError> {
    todo!()
}

struct Encoder<W>(W);

impl<W: Write + Seek> Encoder<W> {
    fn new(_out: W, _channels: usize, _bits: u32, _rate: u32) -> io::Result<Self> {
        todo!()
    }

    fn block(&mut self, _channels: &[Vec<i32>]) -> io::Result<()> {
        todo!()
    }

    fn finish(self) -> io::Result<()> {
        todo!()
    }
}

fn crc8(_data: &[u8]) -> u8 {
    todo!()
}

fn crc16(_data: &[u8]) -> u16 {
    todo!()
}

struct Md5;

impl Md5 {
    fn new() -> Self {
        todo!()
    }

    fn update(&mut self, _data: &[u8]) {
        todo!()
    }

    fn finish(self) -> [u8; 16] {
        todo!()
    }
}

#[cfg(test)]
#[path = "flac_tests.rs"]
mod tests;
