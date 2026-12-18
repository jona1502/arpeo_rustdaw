//! Härtung des Scanner Prozesses (Kind Seite). Stub, kommt im nächsten Commit.

use std::time::Duration;

/// Setzt Grenzen für diesen Prozess. Liefert die Schritte, die fehlschlugen.
pub fn harden_scanner(_timeout: Option<Duration>) -> Vec<&'static str> {
    Vec::new()
}

/// Beendet alle Nachkommen dieses Prozesses.
pub fn kill_descendants() {}

/// Sekunden CPU Zeit, die der Scanner höchstens bekommt.
pub fn cpu_limit_secs(_timeout: Option<Duration>) -> u64 {
    0
}
