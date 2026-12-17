//! Lautheit des Masters (LUFS, True Peak) für den Vollbild Mixer, ohne gpui.
//!
//! Das Trait [`MasterLoudness`] setzt die app um (Messthread über dem Abgriff der Engine, siehe
//! ADR 0004, Nachtrag Master Lautheit). `ui` kennt nur das Trait und die eigenen Werte
//! [`LoudnessView`], kein Protokoll Ereignis. [`LoudnessPoll`] fragt den Port nur ab, solange
//! der Vollbild Mixer offen ist, und nur alle [`LOUDNESS_POLL_SECS`], damit das Lesen den
//! Oberflächen Thread nicht bei jedem Takt kostet.

use std::rc::Rc;

/// Abstand zweier Abfragen des Ports in Sekunden, rund 15 Hz wie die Anzeige der Meter.
pub const LOUDNESS_POLL_SECS: f32 = 1.0 / 15.0;

/// Ab diesem True Peak (ausschließlich) zeigt der Master den Wert rot, in dBTP. Übliche Grenze
/// für Streaming Dienste (EBU R 128 s1, AES TD1004).
pub const TRUE_PEAK_LIMIT_DBTP: f32 = -1.0;

/// Die Werte, die der Master zeigt. `None` heißt noch nicht gemessen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LoudnessView {
    /// Integrierte Lautheit (LUFS I) seit dem letzten Zurücksetzen.
    pub integrated_lufs: Option<f32>,
    /// Größter True Peak seit dem letzten Zurücksetzen in dBTP.
    pub true_peak_dbtp: Option<f32>,
    /// Kurzzeit Lautheit (LUFS S), Fenster von 3 Sekunden.
    pub short_term_lufs: Option<f32>,
    /// Momentane Lautheit (LUFS M), Fenster von 400 Millisekunden.
    pub momentary_lufs: Option<f32>,
}

impl LoudnessView {
    /// Nichts gemessen.
    pub const NONE: Self = Self {
        integrated_lufs: None,
        true_peak_dbtp: None,
        short_term_lufs: None,
        momentary_lufs: None,
    };
}

/// Lautheit des Masters aus der app. Beide Aufrufe kommen vom Oberflächen Thread und dürfen
/// nicht blockieren.
pub trait MasterLoudness {
    /// Die aktuellen Werte.
    fn read(&self) -> LoudnessView;

    /// Setzt integrierte Lautheit und True Peak zurück (Klick auf die Anzeige).
    fn reset(&self);
}

/// Port ohne Messung. Vorgabe, bis die app eine echte einspeist, der Master zeigt dann "—".
#[derive(Clone, Copy, Debug, Default)]
pub struct NoLoudness;

impl MasterLoudness for NoLoudness {
    fn read(&self) -> LoudnessView {
        LoudnessView::NONE
    }

    fn reset(&self) {}
}

/// Ob der True Peak über [`TRUE_PEAK_LIMIT_DBTP`] liegt und rot erscheinen soll.
pub fn true_peak_over(db: Option<f32>) -> bool {
    db.is_some_and(|v| v > TRUE_PEAK_LIMIT_DBTP)
}

/// Fragt den Port gedrosselt ab und merkt sich den zuletzt gezeigten Stand.
pub struct LoudnessPoll {
    port: Rc<dyn MasterLoudness>,
    /// Sekunden seit der letzten Abfrage.
    since: f32,
    shown: LoudnessView,
}

impl Default for LoudnessPoll {
    fn default() -> Self {
        Self::new(Rc::new(NoLoudness))
    }
}

impl LoudnessPoll {
    /// Abfrage über `port`, noch nichts gezeigt.
    pub fn new(port: Rc<dyn MasterLoudness>) -> Self {
        Self {
            port,
            since: LOUDNESS_POLL_SECS,
            shown: LoudnessView::NONE,
        }
    }

    /// Wechselt den Port, der gezeigte Stand beginnt von vorn.
    pub fn set_port(&mut self, port: Rc<dyn MasterLoudness>) {
        *self = Self::new(port);
    }

    /// Der zuletzt gelesene Stand.
    pub fn shown(&self) -> LoudnessView {
        self.shown
    }

    /// Ein Takt der Shell nach `dt` Sekunden. Liest den Port nur, wenn `open` (Vollbild Mixer
    /// offen) und seit der letzten Abfrage [`LOUDNESS_POLL_SECS`] vergangen sind. `true`, wenn
    /// sich der gezeigte Stand geändert hat.
    pub fn tick(&mut self, open: bool, dt: f32) -> bool {
        if !open {
            // Beim nächsten Öffnen gleich lesen, nicht erst nach einer Wartezeit.
            self.since = LOUDNESS_POLL_SECS;
            return false;
        }
        self.since += dt.max(0.0);
        if self.since < LOUDNESS_POLL_SECS {
            return false;
        }
        // Den Rest behalten, damit die Abfragen im Mittel dem Takt folgen, aber nach einer
        // langen Pause nicht mehrere nachholen.
        self.since = (self.since - LOUDNESS_POLL_SECS).min(LOUDNESS_POLL_SECS);
        self.show(self.port.read())
    }

    fn show(&mut self, view: LoudnessView) -> bool {
        let changed = self.shown != view;
        self.shown = view;
        changed
    }

    /// Setzt die Messung zurück. Der gezeigte Stand ist sofort leer, `true` wenn er sich damit
    /// geändert hat.
    pub fn reset(&mut self) -> bool {
        self.port.reset();
        self.show(LoudnessView::NONE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// Port mit festem Stand, der Abfragen und Rückstellungen zählt.
    #[derive(Default)]
    struct Counting {
        view: Cell<LoudnessView>,
        reads: Cell<u32>,
        resets: Cell<u32>,
    }

    impl MasterLoudness for Counting {
        fn read(&self) -> LoudnessView {
            self.reads.set(self.reads.get() + 1);
            self.view.get()
        }

        fn reset(&self) {
            self.resets.set(self.resets.get() + 1);
        }
    }

    fn measured(lufs: f32, tp: f32) -> LoudnessView {
        LoudnessView {
            integrated_lufs: Some(lufs),
            true_peak_dbtp: Some(tp),
            ..LoudnessView::NONE
        }
    }

    #[test]
    fn true_peak_is_red_only_above_minus_one_dbtp() {
        assert!(true_peak_over(Some(-0.9)));
        assert!(true_peak_over(Some(0.5)));
        assert!(!true_peak_over(Some(-1.0)));
        assert!(!true_peak_over(Some(-6.0)));
        assert!(!true_peak_over(None));
        assert!(!true_peak_over(Some(f32::NAN)));
    }

    #[test]
    fn no_port_is_unmeasured() {
        assert_eq!(NoLoudness.read(), LoudnessView::NONE);
        assert_eq!(LoudnessPoll::default().shown(), LoudnessView::NONE);
    }

    #[test]
    fn polls_only_while_the_full_mixer_is_open() {
        let port = Rc::new(Counting::default());
        port.view.set(measured(-14.0, -2.0));
        let mut poll = LoudnessPoll::new(port.clone());
        for _ in 0..100 {
            assert!(!poll.tick(false, 0.016));
        }
        assert_eq!(port.reads.get(), 0);
        assert_eq!(poll.shown(), LoudnessView::NONE);
        // Beim Öffnen gleich der erste Stand, nicht erst nach einer Wartezeit.
        assert!(poll.tick(true, 0.016));
        assert_eq!(port.reads.get(), 1);
        assert_eq!(poll.shown(), measured(-14.0, -2.0));
    }

    #[test]
    fn polls_at_the_meter_cadence_and_reports_only_changes() {
        let port = Rc::new(Counting::default());
        port.view.set(measured(-14.0, -2.0));
        let mut poll = LoudnessPoll::new(port.clone());
        assert!(poll.tick(true, 0.016));
        // Eine Sekunde mit 60 Takten: rund 15 Abfragen, keine bei jedem Takt.
        let mut changed = 0;
        for _ in 0..60 {
            changed += u32::from(poll.tick(true, 1.0 / 60.0));
        }
        let reads = port.reads.get() - 1;
        assert!((13..=16).contains(&reads), "{reads} Abfragen");
        assert_eq!(changed, 0, "gleicher Stand meldet keine Änderung");
        port.view.set(measured(-13.5, -0.5));
        let mut seen = false;
        for _ in 0..8 {
            seen |= poll.tick(true, 1.0 / 60.0);
        }
        assert!(seen);
        assert_eq!(poll.shown(), measured(-13.5, -0.5));
    }

    #[test]
    fn reopening_reads_at_once() {
        let port = Rc::new(Counting::default());
        let mut poll = LoudnessPoll::new(port.clone());
        poll.tick(true, 0.016);
        poll.tick(false, 0.016);
        port.view.set(measured(-9.0, 0.2));
        assert!(poll.tick(true, 0.001));
        assert_eq!(poll.shown(), measured(-9.0, 0.2));
    }

    #[test]
    fn reset_asks_the_port_and_clears_the_display() {
        let port = Rc::new(Counting::default());
        port.view.set(measured(-14.0, -2.0));
        let mut poll = LoudnessPoll::new(port.clone());
        poll.tick(true, 0.016);
        assert!(poll.reset());
        assert_eq!(port.resets.get(), 1);
        assert_eq!(poll.shown(), LoudnessView::NONE);
        // Schon leer: der Port bekommt den Wunsch trotzdem, die Anzeige ändert sich nicht.
        assert!(!poll.reset());
        assert_eq!(port.resets.get(), 2);
    }

    #[test]
    fn a_new_port_starts_unmeasured() {
        let first = Rc::new(Counting::default());
        first.view.set(measured(-14.0, -2.0));
        let mut poll = LoudnessPoll::new(first);
        poll.tick(true, 0.016);
        poll.set_port(Rc::new(NoLoudness));
        assert_eq!(poll.shown(), LoudnessView::NONE);
    }
}
