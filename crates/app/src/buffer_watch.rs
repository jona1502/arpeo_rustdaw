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

/// So lange wird die Geschwindigkeit gemessen, bevor ein Urteil fällt.
pub const SPEED_WINDOW: Duration = Duration::from_secs(1);

/// So viel schneller als die Wanduhr darf der Callback Frames rendern (Anlauf des Treibers
/// füllt zuerst den Puffer, das gleicht ein Fenster von einer Sekunde aus).
pub const SPEED_LIMIT: f64 = 1.25;

/// Wacht darüber, dass die Engine nicht schneller rendert, als die Zeit vergeht.
///
/// Ruft ein Treiber (etwa das ALSA Plugin von PipeWire bei sehr kleiner Periode oder nach
/// Unterläufen) den Callback schneller als in Echtzeit, läuft die Songposition der Engine der
/// Uhr davon: Abspielkopf und Beat sind zu schnell, und je mehr Aussetzer, desto mehr. Das ist
/// keine Frage der Anzeige, die Engine selbst ist zu weit. Die Wache vergleicht die gerenderten
/// Frames mit der verstrichenen Zeit und gibt den Puffer auf, wenn das Verhältnis über
/// [`SPEED_LIMIT`] liegt. Reine Logik wie [`BufferWatch`].
#[derive(Debug, Default)]
pub struct SpeedWatch {
    /// Puffer, Zeitpunkt des Öffnens und gerenderte Frames dabei.
    armed: Option<(u32, Instant, u64)>,
}

impl SpeedWatch {
    /// Beginnt zu messen: `buffer` wurde bei `now` geöffnet, `frames` waren schon gerendert.
    pub fn arm(&mut self, buffer: u32, now: Instant, frames: u64) {
        self.armed = Some((buffer, now, frames));
    }

    /// Hört auf zu messen.
    pub fn disarm(&mut self) {
        self.armed = None;
    }

    /// Verhältnis gerenderter Frames zur Wanduhr (1.0 ist Echtzeit) im Fenster, `None` solange
    /// das Fenster nicht voll ist oder die Rate fehlt.
    pub fn ratio(&self, now: Instant, frames: u64, rate: u32) -> Option<f64> {
        let (_, since, base) = self.armed?;
        let elapsed = now.saturating_duration_since(since);
        if elapsed < SPEED_WINDOW || rate == 0 {
            return None;
        }
        let rendered = frames.saturating_sub(base) as f64;
        Some(rendered / (elapsed.as_secs_f64() * f64::from(rate)))
    }

    /// Das Urteil bei `now`: `Failed` bei zu schnellem Rendern, sonst ruht die Wache bis zum
    /// nächsten Fenster nicht, sondern misst weiter (ein Anlauf zählt nur einmal ins Fenster).
    pub fn check(&mut self, now: Instant, frames: u64, rate: u32) -> Verdict {
        let Some((buffer, ..)) = self.armed else {
            return Verdict::Waiting;
        };
        match self.ratio(now, frames, rate) {
            Some(r) if r > SPEED_LIMIT => {
                self.armed = None;
                Verdict::Failed(buffer)
            }
            // Ein volles Fenster in Echtzeit: weiter messen mit neuem Fenster.
            Some(_) => {
                self.armed = Some((buffer, now, frames));
                Verdict::Waiting
            }
            None => Verdict::Waiting,
        }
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
    fn real_time_rendering_passes_every_window() {
        let t0 = Instant::now();
        let mut w = SpeedWatch::default();
        w.arm(32, t0, 0);
        assert_eq!(w.check(at(t0, 900), 43_200, 48_000), Verdict::Waiting);
        assert_eq!(w.check(at(t0, 1_000), 48_000, 48_000), Verdict::Waiting);
        // Neues Fenster, wieder Echtzeit mit leichtem Vorlauf.
        assert_eq!(
            w.check(at(t0, 2_000), 48_000 + 54_000, 48_000),
            Verdict::Waiting
        );
    }

    #[test]
    fn rendering_faster_than_the_clock_fails_the_buffer() {
        let t0 = Instant::now();
        let mut w = SpeedWatch::default();
        w.arm(16, t0, 100);
        // 1,5 Sekunden Audio in einer Sekunde.
        assert_eq!(
            w.check(at(t0, 1_000), 100 + 72_000, 48_000),
            Verdict::Failed(16)
        );
        // Danach ruht die Wache.
        assert_eq!(w.check(at(t0, 3_000), 1_000_000, 48_000), Verdict::Waiting);
    }

    #[test]
    fn the_speed_needs_a_full_window_and_a_rate() {
        let t0 = Instant::now();
        let mut w = SpeedWatch::default();
        w.arm(16, t0, 0);
        assert_eq!(w.ratio(at(t0, 500), 1_000_000, 48_000), None);
        assert_eq!(w.ratio(at(t0, 2_000), 1_000_000, 0), None);
        let r = w.ratio(at(t0, 2_000), 96_000, 48_000).unwrap();
        assert!((r - 1.0).abs() < 1e-9);
        w.disarm();
        assert_eq!(w.check(at(t0, 2_000), 9_999_999, 48_000), Verdict::Waiting);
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
