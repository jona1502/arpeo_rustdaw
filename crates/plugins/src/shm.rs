//! Geteilter Speicher zwischen DAW und Plugin Prozess (ADR 0023, Stufe 2).
//!
//! Stub bis zum nächsten Commit.

use std::os::fd::{AsFd, OwnedFd};
use std::sync::atomic::{AtomicU32, AtomicU64};

#[cfg(test)]
use std::sync::atomic::Ordering;

/// Kennung am Anfang des Blocks.
pub const MAGIC: u32 = u32::from_le_bytes(*b"RDPH");
/// Version des Aufbaus.
pub const VERSION: u32 = 1;
/// Höchstens so viele Kanäle je Richtung.
pub const MAX_CHANNELS: u32 = 2;
/// Höchste Blockgröße in Frames.
pub const MAX_FRAMES: u32 = 8192;
/// Ergebnis eines Blocks: verarbeitet.
pub const RESULT_OK: u32 = 1;
/// Ergebnis eines Blocks: das Plugin meldete einen Fehler.
pub const RESULT_PLUGIN_ERROR: u32 = 2;
/// Ergebnis eines Blocks: `frames` war ungültig.
pub const RESULT_BAD_BLOCK: u32 = 3;

/// Kopf des Blocks.
#[repr(C)]
pub struct Header {
    pub magic: AtomicU32,
    pub version: AtomicU32,
    pub header_size: AtomicU32,
    pub channels: AtomicU32,
    pub max_frames: AtomicU32,
    pub input_offset: AtomicU32,
    pub output_offset: AtomicU32,
    pub total_size: AtomicU32,
    pub request: AtomicU32,
    pub done: AtomicU32,
    pub frames: AtomicU32,
    pub result: AtomicU32,
    pub request_ns: AtomicU64,
    pub woke_ns: AtomicU64,
}

/// Aufbau eines Blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub channels: u32,
    pub max_frames: u32,
    pub input_offset: usize,
    pub output_offset: usize,
    pub total_size: usize,
}

impl Layout {
    /// Stub.
    pub fn new(_channels: u32, _max_frames: u32) -> Option<Self> {
        None
    }
}

/// Eine Abbildung des Blocks in diesen Prozess.
pub struct SharedBlock {
    _stub: (),
}

impl SharedBlock {
    /// Stub.
    pub fn create(_channels: u32, _max_frames: u32) -> Result<(Self, OwnedFd), String> {
        Err("noch nicht umgesetzt".into())
    }

    /// Stub.
    pub fn open(_fd: impl AsFd) -> Result<Self, String> {
        Err("noch nicht umgesetzt".into())
    }

    /// Stub.
    pub fn layout(&self) -> Layout {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn header(&self) -> &Header {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn input(&self, _channel: u32) -> &[AtomicU32] {
        unimplemented!("nächster Commit")
    }

    /// Stub.
    pub fn output(&self, _channel: u32) -> &[AtomicU32] {
        unimplemented!("nächster Commit")
    }
}

/// Stub.
pub fn now_ns() -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_created_block_opens_with_the_same_layout() {
        let (block, fd) = SharedBlock::create(2, 128).unwrap();
        let other = SharedBlock::open(&fd).unwrap();
        assert_eq!(other.layout(), block.layout());
        assert_eq!(other.input(1).len(), 128);
        assert!(other.input(2).is_empty());
        block.input(1)[5].store(7, Ordering::Relaxed);
        assert_eq!(other.input(1)[5].load(Ordering::Relaxed), 7);
        assert!(block.layout().output_offset >= block.layout().input_offset + 2 * 128 * 4);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_size_of_a_block_is_sealed() {
        let (_block, fd) = SharedBlock::create(2, 64).unwrap();
        assert!(rustix::fs::ftruncate(&fd, 16).is_err());
        assert!(rustix::fs::ftruncate(&fd, 1 << 20).is_err());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_header_with_wrong_sizes_is_rejected() {
        let tamper: [fn(&Header); 5] = [
            |h| h.magic.store(1, Ordering::Relaxed),
            |h| h.version.store(99, Ordering::Relaxed),
            |h| h.max_frames.store(MAX_FRAMES + 1, Ordering::Relaxed),
            |h| h.output_offset.store(64, Ordering::Relaxed),
            |h| h.total_size.store(u32::MAX, Ordering::Relaxed),
        ];
        for f in tamper {
            let (block, fd) = SharedBlock::create(2, 64).unwrap();
            f(block.header());
            assert!(SharedBlock::open(&fd).is_err());
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn layouts_outside_the_limits_do_not_exist() {
        assert!(Layout::new(0, 128).is_none());
        assert!(Layout::new(3, 128).is_none());
        assert!(Layout::new(2, 0).is_none());
        assert!(Layout::new(2, MAX_FRAMES + 1).is_none());
        assert!(Layout::new(2, MAX_FRAMES).is_some());
    }
}
