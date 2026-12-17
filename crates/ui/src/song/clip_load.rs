//! Ladezustand der Audio Quellen und Warten von Play darauf (ADR 0019, Nachtrag Ladeanzeige),
//! ohne gpui.
//!
//! Die app dekodiert jede benutzte Audio Datei im Hintergrund, bis dahin fehlt der Clip im Plan
//! der Engine. Damit die Oberfläche das zeigen kann, meldet die app über das Trait
//! [`ClipLoadPort`] je [`AssetId`], was noch lädt oder gescheitert ist, und bis zu welcher
//! Revision des Song Stands (siehe [`crate::song::publish::SongSnapshot::revision`]) der Plan
//! schon an die Engine unterwegs ist. Bereite Quellen fehlen in der Liste.
//!
//! Die Shell fragt in jedem Timer Takt nur [`ClipLoadPort::version`] ab, ein Zähler ohne
//! Allokation. Erst wenn er sich ändert, liest [`ClipLoadFeed`] die Liste neu.
//!
//! [`PlayWait`] hält ein Play zurück, solange noch etwas lädt ([`play_ready`]), und gibt es frei,
//! sobald alles bereit ist oder [`PLAY_WAIT_TIMEOUT`] um ist.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustdaw_model::AssetId;

/// Längste Zeit, die Play auf ladende Quellen wartet. Danach spielt es trotzdem, ladende Clips
/// setzen dann ein, sobald sie fertig sind.
pub const PLAY_WAIT_TIMEOUT: Duration = Duration::from_secs(10);

/// Zustand einer Quelle, die nicht bereit ist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClipLoad {
    /// Wird dekodiert oder wartet darauf. Ohne Fortschritt, der Dekoder meldet keinen.
    Loading,
    /// Laden ist gescheitert, mit lesbarem Grund.
    Failed(Arc<str>),
}

/// Was die app über das Laden meldet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipLoads {
    /// Ob eine app den Ladezustand meldet. Ohne (Mock Engine, Tests) wartet Play nie.
    pub tracking: bool,
    /// Revision des letzten Song Stands, den die app ganz verarbeitet hat: ihr Plan (oder ihre
    /// Live Werte) ist an die Engine unterwegs. 0 vor dem ersten Stand.
    pub revision: u64,
    /// Quellen, die laden oder gescheitert sind, nach Kennung sortiert, jede einmal.
    pub entries: Vec<(AssetId, ClipLoad)>,
}

impl ClipLoads {
    /// Zustand der Quelle `asset`, `None` wenn sie bereit (oder unbekannt) ist.
    pub fn state(&self, asset: AssetId) -> Option<&ClipLoad> {
        self.entries
            .binary_search_by_key(&asset, |(id, _)| *id)
            .ok()
            .map(|i| &self.entries[i].1)
    }

    /// Ob irgendeine Quelle noch lädt.
    pub fn any_loading(&self) -> bool {
        self.entries
            .iter()
            .any(|(_, state)| matches!(state, ClipLoad::Loading))
    }
}

/// Schnittstelle der app für den Ladezustand. Läuft im UI Thread und muss sofort zurückkehren.
pub trait ClipLoadPort {
    /// Zähler, der sich mit jeder Änderung der Meldung ändert. Wird in jedem Takt gefragt.
    fn version(&self) -> u64;
    /// Schreibt die aktuelle Meldung nach `out`.
    fn read(&self, out: &mut ClipLoads);
}

/// Meldet nichts: kein Laden, Play wartet nie. Vorgabe ohne app.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoLoads;

impl ClipLoadPort for NoLoads {
    fn version(&self) -> u64 {
        0
    }

    fn read(&self, out: &mut ClipLoads) {
        *out = ClipLoads::default();
    }
}

/// Hält die letzte Meldung eines [`ClipLoadPort`] und liest nur bei neuer Version.
pub struct ClipLoadFeed {
    port: Rc<dyn ClipLoadPort>,
    /// Version der gehaltenen Meldung, `None` vor dem ersten Lesen.
    seen: Option<u64>,
    loads: Arc<ClipLoads>,
}

impl Default for ClipLoadFeed {
    fn default() -> Self {
        Self::new(Rc::new(NoLoads))
    }
}

impl ClipLoadFeed {
    /// Feed über `port`. Gelesen wird beim ersten [`ClipLoadFeed::refresh`].
    pub fn new(port: Rc<dyn ClipLoadPort>) -> Self {
        Self {
            port,
            seen: None,
            loads: Arc::new(ClipLoads::default()),
        }
    }

    /// Wechselt die Schnittstelle, gelesen wird beim nächsten Takt.
    pub fn set_port(&mut self, port: Rc<dyn ClipLoadPort>) {
        self.port = port;
        self.seen = None;
    }

    /// Liest die Meldung neu, wenn sich die Version geändert hat. `true`, wenn neu gelesen.
    pub fn refresh(&mut self) -> bool {
        let version = self.port.version();
        if self.seen == Some(version) {
            return false;
        }
        self.seen = Some(version);
        // Hält die Zeitleiste noch die alte Meldung, legt das eine neue an, sonst wird die
        // vorhandene wiederverwendet. Beides nur bei neuer Version, nie in jedem Takt.
        self.port.read(Arc::make_mut(&mut self.loads));
        true
    }

    /// Die zuletzt gelesene Meldung. Der `Arc` ist billig weiterzugeben.
    pub fn loads(&self) -> &Arc<ClipLoads> {
        &self.loads
    }
}

/// Ob Play jetzt starten darf: ohne meldende app immer. Sonst erst, wenn die app den zuletzt
/// gemeldeten Song Stand (`published`) verarbeitet hat, die Oberfläche keinen neueren mehr zu
/// melden hat (`song_current`) und keine Quelle mehr lädt. Gescheiterte Quellen halten nicht auf.
///
/// Bewusst einfach: jede ladende Quelle des Songs hält Play auf, nicht nur Clips nahe am
/// Abspielkopf.
pub fn play_ready(loads: &ClipLoads, published: u64, song_current: bool) -> bool {
    !loads.tracking || (song_current && loads.revision >= published && !loads.any_loading())
}

/// Ein zurückgehaltenes Play.
#[derive(Clone, Copy, Debug)]
pub struct PlayWait {
    /// Seit wann Play wartet, `None` ohne Warten.
    since: Option<Instant>,
    timeout: Duration,
}

impl Default for PlayWait {
    fn default() -> Self {
        Self::new(PLAY_WAIT_TIMEOUT)
    }
}

impl PlayWait {
    /// Wartet höchstens `timeout`.
    pub fn new(timeout: Duration) -> Self {
        Self {
            since: None,
            timeout,
        }
    }

    /// Ob ein Play wartet.
    pub fn waiting(&self) -> bool {
        self.since.is_some()
    }

    /// Play ist gedrückt. `true`: sofort spielen, sonst wartet es ab jetzt.
    pub fn request(&mut self, now: Instant, ready: bool) -> bool {
        if ready {
            self.since = None;
            return true;
        }
        self.since = Some(now);
        false
    }

    /// Bricht das Warten ab (Stop, Play noch einmal). `true`, wenn etwas wartete.
    pub fn cancel(&mut self) -> bool {
        self.since.take().is_some()
    }

    /// Ein Takt: `true`, wenn das wartende Play jetzt losgehen soll, weil alles bereit ist
    /// oder die Wartezeit um ist. Danach wartet nichts mehr.
    pub fn poll(&mut self, now: Instant, ready: bool) -> bool {
        let Some(since) = self.since else {
            return false;
        };
        if ready || now.saturating_duration_since(since) >= self.timeout {
            self.since = None;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    /// Schnittstelle, deren Meldung der Test setzt, und die mitzählt, wie oft gelesen wird.
    #[derive(Default)]
    struct Port {
        version: Cell<u64>,
        loads: RefCell<ClipLoads>,
        reads: Cell<usize>,
    }

    impl ClipLoadPort for Port {
        fn version(&self) -> u64 {
            self.version.get()
        }

        fn read(&self, out: &mut ClipLoads) {
            self.reads.set(self.reads.get() + 1);
            out.clone_from(&self.loads.borrow());
        }
    }

    fn loads(revision: u64, entries: Vec<(u32, ClipLoad)>) -> ClipLoads {
        ClipLoads {
            tracking: true,
            revision,
            entries: entries
                .into_iter()
                .map(|(id, state)| (AssetId(id), state))
                .collect(),
        }
    }

    fn failed(reason: &str) -> ClipLoad {
        ClipLoad::Failed(Arc::from(reason))
    }

    #[test]
    fn state_finds_loading_and_failed_sources() {
        let l = loads(1, vec![(2, ClipLoad::Loading), (5, failed("kaputt"))]);
        assert_eq!(l.state(AssetId(2)), Some(&ClipLoad::Loading));
        assert_eq!(l.state(AssetId(5)), Some(&failed("kaputt")));
        assert_eq!(l.state(AssetId(3)), None, "bereit oder unbekannt");
        assert!(l.any_loading());
        assert!(!loads(1, vec![(5, failed("kaputt"))]).any_loading());
        assert!(!ClipLoads::default().any_loading());
    }

    #[test]
    fn the_feed_reads_only_on_a_new_version() {
        let port = Rc::new(Port::default());
        let mut feed = ClipLoadFeed::new(port.clone());
        assert!(feed.refresh(), "erstes Lesen");
        assert!(!feed.refresh());
        assert!(!feed.refresh());
        assert_eq!(port.reads.get(), 1);
        *port.loads.borrow_mut() = loads(3, vec![(1, ClipLoad::Loading)]);
        port.version.set(1);
        assert!(feed.refresh());
        assert_eq!(port.reads.get(), 2);
        assert_eq!(feed.loads().revision, 3);
        assert!(feed.loads().any_loading());
        assert!(!feed.refresh());
        // Ein neuer Port wird beim nächsten Takt gelesen, auch bei gleicher Version.
        feed.set_port(Rc::new(NoLoads));
        assert!(feed.refresh());
        assert_eq!(**feed.loads(), ClipLoads::default());
    }

    #[test]
    fn without_an_app_play_never_waits() {
        let mut l = ClipLoads::default();
        NoLoads.read(&mut l);
        assert!(!l.tracking);
        assert!(play_ready(&l, 7, false));
    }

    #[test]
    fn play_waits_for_the_app_and_for_loading_sources() {
        // Die app hat den gemeldeten Stand noch nicht verarbeitet.
        assert!(!play_ready(&loads(1, vec![]), 2, true));
        // Die Oberfläche hat noch einen neueren Stand zu melden.
        assert!(!play_ready(&loads(2, vec![]), 2, false));
        // Eine Quelle lädt noch.
        assert!(!play_ready(
            &loads(2, vec![(1, ClipLoad::Loading)]),
            2,
            true
        ));
        // Alles da, gescheiterte Quellen halten nicht auf.
        assert!(play_ready(&loads(2, vec![(1, failed("x"))]), 2, true));
        assert!(play_ready(&loads(3, vec![]), 2, true));
        assert!(play_ready(&loads(0, vec![]), 0, true));
    }

    #[test]
    fn a_ready_song_plays_at_once() {
        let mut w = PlayWait::default();
        assert!(w.request(Instant::now(), true));
        assert!(!w.waiting());
    }

    #[test]
    fn a_waiting_play_starts_once_everything_is_ready() {
        let t0 = Instant::now();
        let mut w = PlayWait::new(Duration::from_secs(10));
        assert!(!w.request(t0, false));
        assert!(w.waiting());
        assert!(!w.poll(t0 + Duration::from_secs(1), false));
        assert!(w.waiting());
        assert!(w.poll(t0 + Duration::from_secs(2), true));
        assert!(!w.waiting());
        assert!(!w.poll(t0 + Duration::from_secs(3), true), "nur einmal");
    }

    #[test]
    fn a_waiting_play_starts_after_the_timeout() {
        let t0 = Instant::now();
        let mut w = PlayWait::new(Duration::from_secs(10));
        w.request(t0, false);
        assert!(!w.poll(t0 + Duration::from_millis(9_999), false));
        assert!(w.poll(t0 + Duration::from_secs(10), false));
        assert!(!w.waiting());
    }

    #[test]
    fn cancel_ends_the_wait() {
        let t0 = Instant::now();
        let mut w = PlayWait::default();
        assert!(!w.cancel(), "nichts wartet");
        w.request(t0, false);
        assert!(w.cancel());
        assert!(!w.waiting());
        assert!(!w.poll(t0 + Duration::from_secs(60), true));
    }

    #[test]
    fn the_timeout_is_ten_seconds() {
        assert_eq!(PLAY_WAIT_TIMEOUT, Duration::from_secs(10));
        assert_eq!(PlayWait::default().timeout, PLAY_WAIT_TIMEOUT);
    }
}
