//! Der Scan auf Systemen, auf denen Arpeo noch keine fremden Plugins lädt (ADR 0078).

use std::path::Path;
use std::time::Duration;

use crate::info::PluginInfo;
pub use crate::scan_types::*;

/// Scannt nichts und meldet das als [`ScanFailure::Spawn`], das keine Datei sperrt.
pub fn run_scan(
    _command: &ScanCommand,
    _file: &Path,
    _timeout: Duration,
) -> Result<Vec<PluginInfo>, ScanFailure> {
    Err(ScanFailure::Spawn(crate::client::OFF.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scan_reports_that_plugins_are_off_and_blames_no_file() {
        let got = run_scan(&ScanCommand::locate(), Path::new("x.clap"), DEFAULT_TIMEOUT);
        assert!(matches!(got, Err(ScanFailure::Spawn(_))), "{got:?}");
    }
}
