//! Kind Seite des Plugin Prozesses (ADR 0023, Stufe 2).
//!
//! Stub bis zum nächsten Commit.

use std::os::fd::RawFd;
use std::path::PathBuf;
use std::process::ExitCode;

/// Kanäle je Richtung, die Stufe 2 unterstützt.
pub const CHANNELS: u32 = 2;

/// Aufruf des Host Programms.
#[derive(Clone, Debug, PartialEq)]
pub struct HostArgs {
    pub plugin: PathBuf,
    pub id: String,
    pub sample_rate: f64,
    pub shm_fd: RawFd,
    pub control_fd: RawFd,
}

/// Stub.
pub fn parse_args(_args: impl Iterator<Item = std::ffi::OsString>) -> Option<HostArgs> {
    None
}

/// Stub.
///
/// # Safety
///
/// Lädt später fremden Code, nur im eigenen Host Prozess aufrufen.
pub unsafe fn run(_args: HostArgs) -> ExitCode {
    ExitCode::from(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Option<HostArgs> {
        parse_args(list.iter().map(std::ffi::OsString::from))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn host_args_need_every_value() {
        let full = [
            "--plugin",
            "/p/x.clap",
            "--id",
            "org.x",
            "--sample-rate",
            "48000",
            "--shm-fd",
            "5",
            "--control-fd",
            "6",
        ];
        let got = args(&full).unwrap();
        assert_eq!(got.plugin, PathBuf::from("/p/x.clap"));
        assert_eq!(got.id, "org.x");
        assert_eq!(got.sample_rate, 48_000.0);
        assert_eq!((got.shm_fd, got.control_fd), (5, 6));
        for skip in 0..full.len() / 2 {
            let mut partial = full.to_vec();
            partial.drain(skip * 2..skip * 2 + 2);
            assert!(args(&partial).is_none(), "{partial:?}");
        }
        let mut bad = full;
        bad[5] = "NaN";
        assert!(args(&bad).is_none());
        bad = full;
        bad[7] = "1";
        assert!(args(&bad).is_none(), "stdout als Speicher");
        assert!(args(&["--bogus", "1"]).is_none());
    }
}
