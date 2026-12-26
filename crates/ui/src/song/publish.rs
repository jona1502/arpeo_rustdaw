//! Übergabe des Songs an die app für den Wiedergabeplan (ADR 0019, Schritt 3), ohne gpui.
//!
//! Die Oberfläche hält das Projekt, die app baut daraus den Plan. Das Trait [`SongSink`] setzt die
//! app um, so wie [`crate::tempo_detect::TempoDetector`]. Die Shell fragt [`SongFeed`] in jedem
//! Timer Takt, ob ein neuer Stand zu melden ist. Gemeldet wird ein unveränderlicher
//! [`SongSnapshot`]: das Projekt mit dem Tempo der Transportleiste und dem Schleifenbereich der
//! Zeitleiste, die Pfade der benutzten Audio Dateien und eine Revision, die mit jeder Meldung
//! steigt.
//!
//! Gedrosselt: höchstens eine Meldung je [`SNAPSHOT_INTERVAL`], während eines Zugs mit der Maus
//! keine. Was sich in der Zwischenzeit ändert, fällt zu einer Meldung zusammen, und der letzte
//! Stand kommt immer an, sobald das Fenster um ist und nichts mehr gezogen wird.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustdaw_model::{AssetId, ClipContent, Project, Tick};

use crate::song::import::AssetTable;

/// Kürzester Abstand zwischen zwei Meldungen.
pub const SNAPSHOT_INTERVAL: Duration = Duration::from_millis(50);

/// So lange darf eine Änderung höchstens auf das Ausklingen einer angehörten Note warten.
pub const MAX_HOLD: Duration = Duration::from_secs(1);

/// Eine Audio Datei, die das Projekt benutzt, mit den Angaben aus der [`AssetTable`].
#[derive(Clone, Debug, PartialEq)]
pub struct AssetSource {
    /// Kennung im Projekt.
    pub id: AssetId,
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Dauer in Sekunden, wie beim Import gelesen.
    pub duration_seconds: f64,
    /// Länge in Ticks bei der Tempo Karte zum Zeitpunkt des Imports, ab Tick 0 gerechnet.
    pub nominal_ticks: Tick,
}

/// Einstellungen des Metronoms außer dem Schalter: reiner Zustand der Oberfläche (gemerkt in
/// `ui.conf`), nicht im Projekt. Sie reisen mit dem Song Stand zum Plan Bauer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClickSettings {
    /// Lautstärke der Klicks in dB gegen den Standardpegel (Akzent -12 dBFS), eine der
    /// [`ClickSettings::VOLUMES`].
    pub volume_db: i8,
    /// Erster Schlag jedes Takts höher und lauter. Aus: alle Schläge gleich.
    pub accent: bool,
    /// Vorzähler vor dem Start der Wiedergabe in Takten, eine der [`ClickSettings::COUNT_INS`].
    pub count_in: u8,
}

impl ClickSettings {
    /// Die Stufen der Lautstärke in dB, von leise nach laut.
    pub const VOLUMES: [i8; 4] = [-12, -6, 0, 6];

    /// Die Stufen des Vorzählers in Takten, 0 ist aus.
    pub const COUNT_INS: [u8; 3] = [0, 1, 2];

    /// Faktor auf den Standardpegel der Klicks.
    pub fn gain(self) -> f32 {
        10f32.powf(f32::from(self.volume_db) / 20.0)
    }
}

impl Default for ClickSettings {
    fn default() -> Self {
        Self {
            volume_db: 0,
            accent: true,
            count_in: 0,
        }
    }
}

/// Unveränderlicher Stand des Songs, wie die app ihn für den Plan braucht.
#[derive(Clone, Debug, PartialEq)]
pub struct SongSnapshot {
    /// Steigt mit jeder Meldung, beginnt bei 1.
    pub revision: u64,
    /// Das Projekt. Die Tempo Karte trägt bei Tick 0 das Tempo der Transportleiste, und
    /// `loop_range` ist der Schleifenbereich der Zeitleiste (auch bei ausgeschalteter Schleife,
    /// ein und aus schaltet die Engine selbst).
    pub project: Arc<Project>,
    /// Die Dateien der Audio Clips, nach Kennung sortiert, jede einmal. Kennungen ohne Eintrag
    /// in der Tabelle (etwa im Demo Projekt) fehlen.
    pub assets: Vec<AssetSource>,
    /// Metronom der Transportleiste an. Reiner Zustand der Oberfläche, nicht im Projekt: die app
    /// hängt dann Klicks an den Plan (siehe `rustdaw_app::metronome`).
    pub metronome: bool,
    /// Lautstärke und Akzent des Metronoms.
    pub click: ClickSettings,
    /// Wo die Wiedergabe gerade ist, `None` im Stillstand. Nur ungefähr und schnell veraltet: die
    /// app lädt damit vor, was gleich klingt.
    pub playing: Option<PlayPoint>,
}

/// Eine Position der laufenden Wiedergabe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayPoint {
    /// Die Position.
    pub tick: Tick,
    /// Wann sie galt.
    pub at: Instant,
}

impl SongSnapshot {
    /// Der Pfad zu einer Kennung, `None` ohne Datei.
    pub fn asset_path(&self, id: AssetId) -> Option<&std::path::Path> {
        self.assets
            .binary_search_by_key(&id, |a| a.id)
            .ok()
            .map(|i| self.assets[i].path.as_path())
    }
}

/// Empfänger der Song Stände. Die app setzt ihn um und reicht den Stand an ihren Plan Bauer
/// weiter. Der Aufruf läuft im UI Thread und muss sofort zurückkehren.
pub trait SongSink {
    /// Ein neuer Stand. Ältere Stände sind damit überholt.
    fn publish(&self, snapshot: SongSnapshot);
}

/// Empfänger, der nichts tut. Vorgabe ohne app, für die Mock Engine und Tests.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoSink;

impl SongSink for NoSink {
    fn publish(&self, _snapshot: SongSnapshot) {}
}

/// Was einen neuen Stand auslöst: Revision der Song Seite (jede übernommene Änderung, auch
/// Undo, Redo und Import), Tempo und Schleifenbereich.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SongKey {
    project_revision: u64,
    bpm_bits: u32,
    loop_range: Option<(Tick, Tick)>,
    metronome: bool,
    click: ClickSettings,
}

impl SongKey {
    /// Schlüssel aus Revision der Song Seite, Tempo in BPM und Schleifenbereich.
    pub fn new(project_revision: u64, bpm: f32, loop_range: Option<(Tick, Tick)>) -> Self {
        Self {
            project_revision,
            // Über die Bits, damit ein kaputtes Tempo (NaN) nicht in jedem Takt neu meldet.
            bpm_bits: bpm.to_bits(),
            loop_range,
            metronome: false,
            click: ClickSettings {
                volume_db: 0,
                accent: true,
                count_in: 0,
            },
        }
    }

    /// Derselbe Schlüssel mit dem Zustand des Metronoms.
    #[must_use]
    pub fn with_metronome(mut self, metronome: bool) -> Self {
        self.metronome = metronome;
        self
    }

    /// Derselbe Schlüssel mit den Einstellungen des Metronoms.
    #[must_use]
    pub fn with_click(mut self, click: ClickSettings) -> Self {
        self.click = click;
        self
    }
}

/// Drosselt und meldet die Stände an einen [`SongSink`].
pub struct SongFeed {
    sink: Rc<dyn SongSink>,
    interval: Duration,
    /// Schlüssel der letzten Meldung.
    sent: Option<SongKey>,
    /// Zeitpunkt der letzten Meldung.
    last: Option<Instant>,
    /// Revision der letzten Meldung.
    revision: u64,
    /// Seit wann die älteste noch nicht gemeldete Änderung wartet, siehe [`SongFeed::may_wait`].
    waiting: Option<Instant>,
}

impl Default for SongFeed {
    fn default() -> Self {
        Self::new(Rc::new(NoSink))
    }
}

impl SongFeed {
    /// Meldet an `sink`, höchstens alle [`SNAPSHOT_INTERVAL`].
    pub fn new(sink: Rc<dyn SongSink>) -> Self {
        Self::with_interval(sink, SNAPSHOT_INTERVAL)
    }

    /// Meldet an `sink`, höchstens alle `interval`.
    pub fn with_interval(sink: Rc<dyn SongSink>, interval: Duration) -> Self {
        Self {
            sink,
            interval,
            sent: None,
            last: None,
            revision: 0,
            waiting: None,
        }
    }

    /// Wechselt den Empfänger. Der neue bekommt beim nächsten Takt den aktuellen Stand.
    pub fn set_sink(&mut self, sink: Rc<dyn SongSink>) {
        self.sink = sink;
        self.sent = None;
        self.last = None;
    }

    /// Revision der letzten Meldung, 0 vor der ersten.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Ob der Stand zu `key` schon gemeldet ist, also nichts Neueres mehr aussteht.
    pub fn is_current(&self, key: SongKey) -> bool {
        self.sent == Some(key)
    }

    /// Ob der Stand zu `key` noch auf eine angehörte Note warten darf: höchstens [`MAX_HOLD`] ab
    /// der ersten Änderung, die noch nicht gemeldet ist, sonst hielte schnelles Spielen ihn
    /// beliebig lange auf.
    pub fn may_wait(&mut self, key: SongKey, now: Instant) -> bool {
        if self.sent == Some(key) {
            self.waiting = None;
            return false;
        }
        let since = *self.waiting.get_or_insert(now);
        now.saturating_duration_since(since) < MAX_HOLD
    }

    /// Ein Takt: meldet den Stand, wenn sich `key` seit der letzten Meldung geändert hat, nichts
    /// gezogen wird (`busy`) und das Fenster seit der letzten Meldung um ist. `build` baut den
    /// Stand zur neuen Revision und läuft nur dann. Gibt die gemeldete Revision zurück.
    pub fn poll(
        &mut self,
        key: SongKey,
        busy: bool,
        now: Instant,
        build: impl FnOnce(u64) -> SongSnapshot,
    ) -> Option<u64> {
        if busy || self.sent == Some(key) {
            return None;
        }
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < self.interval)
        {
            return None;
        }
        self.revision += 1;
        self.sent = Some(key);
        self.last = Some(now);
        self.waiting = None;
        self.sink.publish(build(self.revision));
        Some(self.revision)
    }
}

/// Baut den Stand aus dem Projekt der Song Seite, ihrer Datei Tabelle, dem Tempo der
/// Transportleiste und dem Schleifenbereich der Zeitleiste.
pub fn build_snapshot(
    revision: u64,
    project: &Project,
    assets: &AssetTable,
    bpm: f32,
    loop_range: Option<(Tick, Tick)>,
) -> SongSnapshot {
    let mut project = project.clone();
    // Das Tempo der Transportleiste ist das, was der Nutzer einstellt und hört. Die Tempo Karte
    // des Projekts pflegt die Oberfläche noch nicht (ADR 0019, Antwort 7).
    project.tempo_map.set_tempo(Tick::ZERO, f64::from(bpm));
    project.loop_range = loop_range;
    let used: BTreeSet<AssetId> = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter_map(|c| match c.content {
            ClipContent::Audio { asset, .. } => Some(asset),
            ClipContent::Midi { .. } => None,
        })
        .collect();
    let assets = used
        .into_iter()
        .filter_map(|id| {
            let info = assets.get(id)?;
            Some(AssetSource {
                id,
                path: info.path.clone(),
                duration_seconds: info.duration_seconds,
                nominal_ticks: info.nominal_ticks,
            })
        })
        .collect();
    SongSnapshot {
        revision,
        project: Arc::new(project),
        assets,
        metronome: false,
        click: ClickSettings::default(),
        playing: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::path::Path;

    use rustdaw_model::{Clip, ClipContent, ClipId, Rgb, Track, TrackKind};

    use crate::history::History;
    use crate::song::import::{
        AssetInfo, AudioInfo, AudioProbe, DropTarget, ProbeError, plan_import, probe_files,
    };
    use crate::theme::Theme;

    /// Hält jede Meldung fest.
    #[derive(Default)]
    struct Recording(RefCell<Vec<SongSnapshot>>);

    impl SongSink for Recording {
        fn publish(&self, snapshot: SongSnapshot) {
            self.0.borrow_mut().push(snapshot);
        }
    }

    impl Recording {
        fn names(&self) -> Vec<(u64, String)> {
            self.0
                .borrow()
                .iter()
                .map(|s| (s.revision, s.project.name.clone()))
                .collect()
        }
    }

    /// Leseschicht, die jede Datei mit zwei Sekunden annimmt.
    struct TwoSeconds;

    impl AudioProbe for TwoSeconds {
        fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
            Ok(AudioInfo {
                duration_seconds: 2.0,
                peaks: vec![0.5],
                detail: None,
            })
        }
    }

    fn info(path: &str) -> AssetInfo {
        AssetInfo {
            path: PathBuf::from(path),
            duration_seconds: 1.5,
            nominal_ticks: Tick(1_440),
            peaks: Vec::new(),
            detail: None,
        }
    }

    fn audio_clip(id: u32, asset: AssetId) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(0),
            length: Tick(960),
            offset: Tick(0),
            name: format!("c{id}"),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset,
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
            },
        }
    }

    fn named(revision: u64, name: &str) -> SongSnapshot {
        SongSnapshot {
            revision,
            project: Arc::new(Project::new(name)),
            assets: Vec::new(),
            metronome: false,
            click: ClickSettings::default(),
            playing: None,
        }
    }

    fn feed(rec: &Rc<Recording>) -> SongFeed {
        SongFeed::with_interval(rec.clone(), Duration::from_millis(50))
    }

    fn ms(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    fn key(rev: u64) -> SongKey {
        SongKey::new(rev, 120.0, None)
    }

    #[test]
    fn a_change_waits_for_a_sound_but_never_longer_than_the_limit() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        let limit = MAX_HOLD.as_millis() as u64;
        // Jede Taste ändert den Schlüssel, die Frist zählt ab der ersten Änderung.
        assert!(feed.may_wait(key(1), t0));
        assert!(feed.may_wait(key(2), ms(t0, limit - 1)));
        assert!(!feed.may_wait(key(3), ms(t0, limit)));
        let project = Project::new("t");
        let build = |rev| build_snapshot(rev, &project, &AssetTable::new(), 120.0, None);
        assert_eq!(feed.poll(key(3), false, ms(t0, limit), build), Some(1));
        // Danach ist die Frist neu, ohne Änderung wartet nichts.
        assert!(!feed.may_wait(key(3), ms(t0, limit + 1)));
        assert!(feed.may_wait(key(4), ms(t0, limit + 500)));
    }

    #[test]
    fn only_used_assets_are_listed_once_and_sorted() {
        let mut assets = AssetTable::new();
        let a = assets.register(info("/m/a.wav"));
        let b = assets.register(info("/m/b.wav"));
        let _unused = assets.register(info("/m/unused.wav"));
        let mut project = Project::new("t");
        let id = project.next_track_id();
        let mut track = Track::new(id, "Audio", Rgb(1, 2, 3), TrackKind::Audio);
        track.clips.push(audio_clip(1, b));
        track.clips.push(audio_clip(2, a));
        track.clips.push(audio_clip(3, b));
        // Wie im Demo Projekt: eine Kennung ohne Datei.
        track.clips.push(audio_clip(4, AssetId(99)));
        project.tracks.push(track);

        let snap = build_snapshot(7, &project, &assets, 120.0, None);

        assert_eq!(snap.revision, 7);
        let ids: Vec<AssetId> = snap.assets.iter().map(|s| s.id).collect();
        assert_eq!(ids, vec![a, b]);
        assert_eq!(snap.asset_path(a), Some(Path::new("/m/a.wav")));
        assert_eq!(snap.asset_path(b), Some(Path::new("/m/b.wav")));
        assert_eq!(snap.asset_path(AssetId(99)), None);
        assert_eq!(snap.assets[0].duration_seconds, 1.5);
        assert_eq!(snap.assets[0].nominal_ticks, Tick(1_440));
        assert_eq!(snap.project.tracks[0].clips.len(), 4);
    }

    #[test]
    fn tempo_and_loop_range_go_into_the_project() {
        let project = Project::new("t");
        let range = Some((Tick(960), Tick(4 * 960)));
        let snap = build_snapshot(1, &project, &AssetTable::new(), 133.0, range);
        assert_eq!(snap.project.tempo_map.tempo_at(Tick::ZERO), 133.0);
        assert_eq!(snap.project.tempo_map.tempo_points().len(), 1);
        assert_eq!(snap.project.loop_range, range);
    }

    #[test]
    fn import_undo_and_redo_change_the_listed_files() {
        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let mut history = History::new();
        let paths = vec![PathBuf::from("/m/kick.wav"), PathBuf::from("/m/pad.wav")];
        let plan = plan_import(
            &mut project,
            &mut assets,
            &Theme::dark(),
            probe_files(&TwoSeconds, &paths),
            DropTarget::new_track(Tick(0)),
        );
        let edit = plan.edit.expect("Import plant einen Edit");
        crate::history::Edit::apply_project(&edit, &mut project);
        history.push(edit);

        let files = |p: &Project| -> Vec<PathBuf> {
            build_snapshot(1, p, &assets, 120.0, None)
                .assets
                .into_iter()
                .map(|a| a.path)
                .collect()
        };
        assert_eq!(files(&project), paths);
        history.undo_in(&mut project);
        assert!(files(&project).is_empty());
        history.redo_in(&mut project);
        assert_eq!(files(&project), paths);
    }

    #[test]
    fn a_key_is_current_only_once_it_is_published() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        assert!(!feed.is_current(key(0)), "vor der ersten Meldung");
        feed.poll(key(0), false, t0, |r| named(r, "a"));
        assert!(feed.is_current(key(0)));
        // Gedrosselt: der neue Stand wartet noch.
        assert_eq!(
            feed.poll(key(1), false, ms(t0, 10), |r| named(r, "b")),
            None
        );
        assert!(!feed.is_current(key(1)));
        feed.poll(key(1), false, ms(t0, 100), |r| named(r, "b"));
        assert!(feed.is_current(key(1)));
    }

    #[test]
    fn the_first_poll_publishes_and_an_unchanged_key_does_not() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        assert_eq!(feed.poll(key(0), false, t0, |r| named(r, "a")), Some(1));
        assert_eq!(
            feed.poll(key(0), false, ms(t0, 500), |r| named(r, "b")),
            None
        );
        assert_eq!(rec.names(), vec![(1, "a".to_string())]);
        assert_eq!(feed.revision(), 1);
    }

    #[test]
    fn toggling_the_metronome_publishes_a_new_revision() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        let off = SongKey::new(0, 120.0, None);
        feed.poll(off, false, t0, |r| named(r, "off"));
        let on = off.with_metronome(true);
        assert_eq!(
            feed.poll(on, false, ms(t0, 100), |r| named(r, "on")),
            Some(2)
        );
        assert!(feed.is_current(on) && !feed.is_current(off));
    }

    #[test]
    fn changing_the_click_settings_publishes_a_new_revision() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        let base = SongKey::new(0, 120.0, None).with_metronome(true);
        feed.poll(base, false, t0, |r| named(r, "a"));
        let quiet = base.with_click(ClickSettings {
            volume_db: -6,
            accent: true,
            count_in: 0,
        });
        assert_eq!(
            feed.poll(quiet, false, ms(t0, 100), |r| named(r, "b")),
            Some(2)
        );
        let flat = base.with_click(ClickSettings {
            volume_db: -6,
            accent: false,
            count_in: 0,
        });
        assert_eq!(
            feed.poll(flat, false, ms(t0, 200), |r| named(r, "c")),
            Some(3)
        );
        assert!(feed.is_current(flat) && !feed.is_current(quiet));
    }

    #[test]
    fn volume_steps_scale_the_gain_in_db() {
        let g = |db| ClickSettings {
            volume_db: db,
            accent: true,
            count_in: 0,
        };
        assert_eq!(g(0).gain(), 1.0);
        assert!((g(6).gain() - 1.995_262_3).abs() < 1e-5);
        assert!((g(-6).gain() - 0.501_187_2).abs() < 1e-5);
        assert_eq!(ClickSettings::default(), g(0));
    }

    #[test]
    fn every_trigger_publishes_a_new_revision() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        let range = Some((Tick(0), Tick(960)));
        feed.poll(SongKey::new(0, 120.0, None), false, t0, |r| {
            named(r, "start")
        });
        // Edit, Undo und Import zählen die Revision der Seite hoch.
        feed.poll(SongKey::new(1, 120.0, None), false, ms(t0, 100), |r| {
            named(r, "edit")
        });
        feed.poll(SongKey::new(1, 125.0, None), false, ms(t0, 200), |r| {
            named(r, "tempo")
        });
        feed.poll(SongKey::new(1, 125.0, range), false, ms(t0, 300), |r| {
            named(r, "loop")
        });
        assert_eq!(
            rec.names(),
            vec![
                (1, "start".to_string()),
                (2, "edit".to_string()),
                (3, "tempo".to_string()),
                (4, "loop".to_string()),
            ]
        );
    }

    #[test]
    fn changes_within_the_interval_coalesce_into_the_final_state() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        feed.poll(key(0), false, t0, |r| named(r, "0"));
        // Drei schnelle Änderungen im Fenster: keine wird sofort gemeldet.
        for (i, at) in [(1, 10), (2, 20), (3, 30)] {
            assert_eq!(
                feed.poll(key(i), false, ms(t0, at), |r| named(r, "zu früh")),
                None
            );
        }
        // Nach dem Fenster kommt nur der letzte Stand, einmal.
        assert_eq!(
            feed.poll(key(3), false, ms(t0, 50), |r| named(r, "3")),
            Some(2)
        );
        assert_eq!(
            feed.poll(key(3), false, ms(t0, 200), |r| named(r, "x")),
            None
        );
        assert_eq!(
            rec.names(),
            vec![(1, "0".to_string()), (2, "3".to_string())]
        );
    }

    #[test]
    fn nothing_is_published_while_dragging() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        feed.poll(key(0), false, t0, |r| named(r, "0"));
        // Ein langer Zug, der unterwegs die Revision ändert (etwa der Schleifenbereich).
        for step in 1..20 {
            assert_eq!(
                feed.poll(key(step), true, ms(t0, 100 * step), |r| named(r, "zug")),
                None
            );
        }
        // Loslassen: der Endstand kommt sofort.
        assert_eq!(
            feed.poll(key(19), false, ms(t0, 2_000), |r| named(r, "los")),
            Some(2)
        );
        assert_eq!(
            rec.names(),
            vec![(1, "0".to_string()), (2, "los".to_string())]
        );
    }

    #[test]
    fn a_broken_tempo_is_not_published_on_every_tick() {
        let rec = Rc::new(Recording::default());
        let mut feed = feed(&rec);
        let t0 = Instant::now();
        let nan = SongKey::new(0, f32::NAN, None);
        feed.poll(nan, false, t0, |r| named(r, "a"));
        assert_eq!(feed.poll(nan, false, ms(t0, 500), |r| named(r, "b")), None);
        assert_eq!(rec.0.borrow().len(), 1);
    }

    #[test]
    fn a_new_sink_gets_the_current_state() {
        let first = Rc::new(Recording::default());
        let second = Rc::new(Recording::default());
        let mut feed = feed(&first);
        let t0 = Instant::now();
        feed.poll(key(4), false, t0, |r| named(r, "a"));
        feed.set_sink(second.clone());
        assert_eq!(
            feed.poll(key(4), false, ms(t0, 1), |r| named(r, "b")),
            Some(2)
        );
        assert_eq!(first.names(), vec![(1, "a".to_string())]);
        assert_eq!(second.names(), vec![(2, "b".to_string())]);
    }
}
