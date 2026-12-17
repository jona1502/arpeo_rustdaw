//! Prüft, ob ein kleiner Puffer (16, 32 Frames) wirklich läuft.
//!
//! Über das ALSA Plugin von PipeWire öffnet eine zu kleine Periode ohne Fehler und ruft den
//! Callback nur einmal auf (Stille). Direkte Hardware Geräte können kleine Perioden ebenfalls
//! annehmen und nie bedienen. Die Wache sieht das am Blockzähler: kommen nach dem Öffnen binnen
//! [`PROOF_TIMEOUT`] keine [`PROOF_BLOCKS`] Blöcke an, gilt der Puffer als gescheitert und die
//! Steuerung öffnet die nächste Stufe (siehe [`crate::stream_host::step_up`]).
//!
//! Reine Logik mit Zeit und Zähler als Eingabe, ohne Gerät und ohne Uhr.

use std::time::{Duration, Instant};

/// So lange hat ein kleiner Puffer, sich zu bewähren.
pub const PROOF_TIMEOUT: Duration = Duration::from_millis(500);

/// So viele Blöcke müssen seit dem Öffnen angekommen sein. Der Rückfall Fall ist ein einzelner
/// Aufruf, also genügt eine Zahl knapp darüber.
pub const PROOF_BLOCKS: u64 = 4;

/// Das Urteil der Wache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nichts zu prüfen oder noch zu früh.
    Waiting,
    /// Der Puffer läuft, die Wache ist fertig.
    Proven,
    /// Keine Blöcke binnen der Frist, der Puffer `buffer` läuft hier nicht.
    Failed(u32),
}

/// Die Wache über einen kleinen Puffer.
#[derive(Debug, Default)]
pub struct BufferWatch {
    /// Puffer, Zeitpunkt des Öffnens und Blockzähler dabei.
    armed: Option<(u32, Instant, u64)>,
}

impl BufferWatch {
    /// Beginnt zu prüfen: `buffer` wurde bei `now` geöffnet, der Zähler stand auf `blocks`.
    /// Puffer ab [`crate::stream_host::SAFE_BUFFER`] brauchen keine Prüfung.
    pub fn arm(&mut self, buffer: u32, now: Instant, blocks: u64) {
        self.armed = (buffer < crate::stream_host::SAFE_BUFFER).then_some((buffer, now, blocks));
    }

    /// Hört auf zu prüfen, etwa weil der Nutzer einen neuen Stream wählt.
    pub fn disarm(&mut self) {
        self.armed = None;
    }

    /// Ob geprüft wird.
    pub fn is_armed(&self) -> bool {
        self.armed.is_some()
    }

    /// Das Urteil bei `now` mit dem Blockzähler `blocks`. Nach `Proven` oder `Failed` ruht die
    /// Wache bis zum nächsten [`BufferWatch::arm`].
    pub fn check(&mut self, now: Instant, blocks: u64) -> Verdict {
        let Some((buffer, since, base)) = self.armed else {
            return Verdict::Waiting;
        };
        if blocks.saturating_sub(base) >= PROOF_BLOCKS {
            self.armed = None;
            return Verdict::Proven;
        }
        if now.saturating_duration_since(since) >= PROOF_TIMEOUT {
            self.armed = None;
            return Verdict::Failed(buffer);
        }
        Verdict::Waiting
    }
}

/// Der Text der Meldung, wenn `failed` nicht läuft und `next` geöffnet wird.
pub fn fallback_notice(failed: u32, next: u32) -> String {
    format!("Puffer {failed} läuft hier nicht, zurück auf {next}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn a_running_stream_is_proven_without_waiting_for_the_timeout() {
        let t0 = Instant::now();
        let mut w = BufferWatch::default();
        w.arm(32, t0, 0);
        assert_eq!(w.check(at(t0, 10), 2), Verdict::Waiting);
        assert_eq!(w.check(at(t0, 20), 40), Verdict::Proven);
        assert!(!w.is_armed());
        assert_eq!(w.check(at(t0, 900), 40), Verdict::Waiting);
    }

    #[test]
    fn one_single_callback_is_a_failure_after_the_timeout() {
        let t0 = Instant::now();
        let mut w = BufferWatch::default();
        w.arm(32, t0, 0);
        assert_eq!(w.check(at(t0, 499), 1), Verdict::Waiting);
        assert_eq!(w.check(at(t0, 500), 1), Verdict::Failed(32));
        assert!(!w.is_armed());
    }

    #[test]
    fn no_callback_at_all_fails_too() {
        let t0 = Instant::now();
        let mut w = BufferWatch::default();
        w.arm(16, t0, 0);
        assert_eq!(w.check(at(t0, 2000), 0), Verdict::Failed(16));
    }

    #[test]
    fn the_counter_is_taken_relative_to_the_open() {
        let t0 = Instant::now();
        let mut w = BufferWatch::default();
        w.arm(16, t0, 1000);
        assert_eq!(w.check(at(t0, 100), 1002), Verdict::Waiting);
        assert_eq!(w.check(at(t0, 600), 1003), Verdict::Failed(16));
    }

    #[test]
    fn safe_buffers_and_a_disarmed_watch_are_never_checked() {
        let t0 = Instant::now();
        let mut w = BufferWatch::default();
        w.arm(64, t0, 0);
        assert!(!w.is_armed());
        w.arm(16, t0, 0);
        w.disarm();
        assert_eq!(w.check(at(t0, 5000), 0), Verdict::Waiting);
    }

    #[test]
    fn the_notice_names_the_failed_size() {
        assert_eq!(
            fallback_notice(32, 64),
            "Puffer 32 läuft hier nicht, zurück auf 64"
        );
        assert_eq!(
            fallback_notice(16, 32),
            "Puffer 16 läuft hier nicht, zurück auf 32"
        );
    }
}
