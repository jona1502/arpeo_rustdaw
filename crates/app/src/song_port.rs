//! Empfang der Song Stände aus der Oberfläche und Bau des Plans (ADR 0019, Schritte 3 und 5).
//!
//! Die Oberfläche meldet über [`SongSink`] gedrosselt einen [`SongSnapshot`]. [`ChannelSink`]
//! reicht ihn über einen Kanal an einen eigenen Thread weiter, der UI Thread wartet nie. Dort
//! hält [`SongOwner`] den letzten Stand und gleicht den [`ClipLoader`] damit ab: jede benutzte
//! Audio Datei wird verlangt, unbenutzte fallen heraus. Fehler beim Laden landen einmal auf
//! stderr.
//!
//! Sobald sich der Song (Revision) oder die bereiten Puffer (Generation des Laders) ändern, baut
//! der Thread mit [`crate::plan_build::build_plan`] einen neuen Plan und schickt ihn über
//! [`PlanOutbox`] an die Brücke, die ihn an die Engine reicht. Hat sich nur Lautstärke, Pan, Mute
//! oder Solo von Spuren geändert (der Mixer), schickt er stattdessen Live Werte
//! ([`crate::plan_live`]), ohne Plan Tausch. Meldet die Brücke eine neue Engine
//! ([`ChannelSink::rate_notifier`]), lädt der Lader auf deren Rate und der Plan wird neu gebaut.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustdaw_engine::{Plan, PlanTrackValue};
use rustdaw_model::TrackId;
use rustdaw_ui::song::publish::{SongSink, SongSnapshot};

use crate::clip_loader::{ClipLoader, DEFAULT_WORKERS};
use crate::clip_status::LoadStatus;
use crate::clip_sync::ClipSync;
use crate::insert_model::model_inserts;
use crate::insert_sync::TrackInserts;
use crate::master_model::master_slots;
use crate::master_sync::MasterSlots;
use crate::metronome::{Click, add_clicks, add_count_in};
use crate::plan_build::{AssetTiming, PlanIds, build_live_plan};
use crate::plan_link::PlanOutbox;
use crate::plan_live::{mix_changes, plan_track_ids};
use crate::play_heads::PlayHeads;
use crate::plugin_rack::PluginRack;
use crate::tune_learn::Material;

/// Wie oft der Thread nach fertigen Ladevorgängen schaut, solange etwas lädt.
pub const LOAD_POLL: Duration = Duration::from_millis(20);

/// Nachricht an den Thread von [`spawn`].
#[derive(Debug)]
pub enum SongMessage {
    /// Ein neuer Stand des Songs.
    Snapshot(SongSnapshot),
    /// Eine neue Engine mit dieser Rate ist eingehängt.
    EngineRate(u32),
}

/// Schickt jeden Stand über einen Kanal an den Thread von [`spawn`]. Kehrt sofort zurück.
pub struct ChannelSink {
    tx: Sender<SongMessage>,
}

impl ChannelSink {
    /// Sender und Empfänger eines neuen Kanals.
    pub fn channel() -> (Self, Receiver<SongMessage>) {
        let (tx, rx) = mpsc::channel();
        (Self { tx }, rx)
    }

    /// Meldet dem Thread die Rate einer neuen Engine, für [`crate::plan_link::PlanInbox`]. Der
    /// Thread endet erst, wenn auch dieser Melder fallen gelassen ist.
    pub fn rate_notifier(&self) -> impl FnMut(u32) + 'static {
        let tx = self.tx.clone();
        move |rate| {
            let _ = tx.send(SongMessage::EngineRate(rate));
        }
    }
}

impl SongSink for ChannelSink {
    fn publish(&self, snapshot: SongSnapshot) {
        // Ist der Thread weg, gibt es niemanden mehr, der den Stand braucht.
        let _ = self.tx.send(SongMessage::Snapshot(snapshot));
    }
}

/// Was der Thread des Songs an die Brücke schickt.
#[derive(Debug)]
pub enum SongUpdate {
    /// Ein neuer Plan mit der `TrackId` jeder Plan Spur (Index wie `Plan::tracks`).
    Plan {
        /// Der Plan, noch nicht normalisiert.
        plan: Box<Plan>,
        /// Die Id jeder Plan Spur.
        tracks: Vec<TrackId>,
    },
    /// Nur Lautstärke, Pan, Mute oder Solo haben sich geändert: Live Werte je Plan Spur.
    Live(Vec<(usize, PlanTrackValue)>),
}

/// Besitzer des letzten Stands und des Laders, außerhalb des UI Threads.
pub struct SongOwner {
    sync: ClipSync,
    latest: Option<SongSnapshot>,
    /// Revision des Stands und Generation des Laders beim letzten [`SongOwner::plan_due`].
    planned: Option<(u64, u64)>,
    /// Der Stand des letzten Plans oder der letzten Live Werte, Grundlage für den Vergleich.
    baseline: Option<SongSnapshot>,
    ids: PlanIds,
    /// Welche Ströme schon an ihrer Stelle laufen.
    heads: PlayHeads,
    /// Die zuletzt an die Brücke geschickten Inserts.
    inserts: Option<Vec<TrackInserts>>,
    /// Revision und Rate des zuletzt geschickten Materials.
    material: Option<(u64, u32)>,
    /// Die zuletzt an die Brücke geschickten Master Plätze.
    master: Option<MasterSlots>,
    /// Die Plugins des Projekts, `None` ohne (Tests).
    rack: Option<Arc<PluginRack>>,
}

impl SongOwner {
    /// Besitzer über einem Lader.
    pub fn new(loader: ClipLoader) -> Self {
        Self {
            sync: ClipSync::new(loader),
            latest: None,
            planned: None,
            baseline: None,
            ids: PlanIds::new(),
            heads: PlayHeads::default(),
            inserts: None,
            material: None,
            master: None,
            rack: None,
        }
    }

    /// Hält ab jetzt auch die Plugins in `rack` auf dem Stand des Songs.
    pub fn use_rack(&mut self, rack: Arc<PluginRack>) {
        rack.set_rate(self.sync.loader().sample_rate());
        self.rack = Some(rack);
    }

    /// Übernimmt einen neuen Stand und gleicht den Lader damit ab. Gibt die Zahl der neu
    /// gestarteten Ladevorgänge zurück.
    pub fn receive(&mut self, snapshot: SongSnapshot) -> usize {
        let started = self.sync.sync(
            snapshot
                .assets
                .iter()
                .map(|asset| (asset.id, asset.path.as_path())),
        );
        if let Some(rack) = &self.rack {
            rack.sync(&snapshot.project);
        }
        self.latest = Some(snapshot);
        started
    }

    /// Holt fertige Ladevorgänge ab. Gibt neue Fehler zurück, jeden einmal.
    pub fn poll(&mut self) -> Vec<String> {
        self.sync.poll()
    }

    /// Wie [`SongOwner::poll`], wartet aber, bis nichts mehr lädt. Für Tests.
    pub fn wait_idle(&mut self, timeout: Duration) -> Vec<String> {
        self.sync.wait_idle(timeout)
    }

    /// Der letzte Stand, `None` vor dem ersten.
    pub fn latest(&self) -> Option<&SongSnapshot> {
        self.latest.as_ref()
    }

    /// Lader und Pfade.
    pub fn sync(&self) -> &ClipSync {
        &self.sync
    }

    /// Eine neue Engine mit der Rate `sample_rate` ist eingehängt. Der Lader lädt bei einer
    /// anderen Rate alles neu, und der Plan ist in jedem Fall wieder fällig, denn die neue Engine
    /// hat noch keinen.
    pub fn set_engine_rate(&mut self, sample_rate: u32) {
        self.sync.set_sample_rate(sample_rate);
        if let Some(rack) = &self.rack {
            rack.set_rate(sample_rate);
        }
        self.planned = None;
        self.heads.clear();
    }

    /// Der Stand, wenn sich seit dem letzten Aufruf Song (Revision) oder bereite Puffer
    /// (Generation des Laders) geändert haben oder eine neue Engine da ist, sonst `None`.
    pub fn plan_due(&mut self) -> Option<&SongSnapshot> {
        let latest = self.latest.as_ref()?;
        let inputs = (latest.revision, self.sync.loader().generation());
        if self.planned == Some(inputs) {
            return None;
        }
        self.planned = Some(inputs);
        Some(latest)
    }

    /// Was die Brücke als Nächstes braucht, wenn sich etwas geändert hat (siehe
    /// [`SongOwner::plan_due`]). Hat sich gegenüber dem letzten Plan oder den letzten Live Werten
    /// nur Lautstärke, Pan, Mute oder Solo von Spuren geändert, bei denselben Quellen und
    /// derselben Engine, sind das Live Werte ([`mix_changes`]): kein Tausch, gehaltene Noten
    /// klingen weiter. Sonst ein neuer Plan. Eine neue Revision ohne Änderung ergibt nichts.
    pub fn next_update(&mut self) -> Option<SongUpdate> {
        let latest = self.latest.as_ref()?;
        let generation = self.sync.loader().generation();
        let inputs = (latest.revision, generation);
        if self.planned == Some(inputs) {
            return None;
        }
        let same_buffers = matches!(self.planned, Some((_, g)) if g == generation);
        if same_buffers
            && let Some(base) = &self.baseline
            && base.assets == latest.assets
            && base.metronome == latest.metronome
            && base.click == latest.click
            && let Some(values) = mix_changes(&base.project, &latest.project)
        {
            self.planned = Some(inputs);
            self.baseline = Some(latest.clone());
            return (!values.is_empty()).then_some(SongUpdate::Live(values));
        }
        let (plan, tracks) = self.build()?;
        Some(SongUpdate::Plan { plan, tracks })
    }

    /// Art und Bypass der Insert Plätze aller Spuren des letzten Stands, wenn sie sich seit dem
    /// letzten Aufruf geändert haben (beim ersten Stand immer), sonst `None`.
    pub fn next_inserts(&mut self) -> Option<Vec<TrackInserts>> {
        let inserts = model_inserts(&self.latest.as_ref()?.project);
        if self.inserts.as_ref() == Some(&inserts) {
            return None;
        }
        self.inserts = Some(inserts.clone());
        Some(inserts)
    }

    /// Der Stand, aus dem Tune lernt ([`crate::tune_learn`]), nach jeder neuen Revision oder
    /// Rate einmal.
    pub fn next_material(&mut self) -> Option<Material> {
        let latest = self.latest.as_ref()?;
        let key = (latest.revision, self.sync.loader().sample_rate());
        if self.material == Some(key) {
            return None;
        }
        self.material = Some(key);
        let paths = latest.assets.iter().map(|a| (a.id, a.path.clone()));
        Some(Material {
            project: Arc::clone(&latest.project),
            assets: Arc::new(timings(latest)),
            paths: Arc::new(paths.collect()),
            sample_rate: key.1,
        })
    }

    /// Art und Bypass der Master Plätze des letzten Stands, wenn sie sich seit dem letzten
    /// Aufruf geändert haben (beim ersten Stand immer), sonst `None`.
    pub fn next_master(&mut self) -> Option<MasterSlots> {
        let slots = master_slots(&self.latest.as_ref()?.project);
        if self.master == Some(slots) {
            return None;
        }
        self.master = Some(slots);
        Some(slots)
    }

    /// Ein neuer Plan, wenn er fällig ist (siehe [`SongOwner::plan_due`]), für die Rate des
    /// Laders und mit allen Quellen, die bereit sind. Kennungen zählen ab 1.
    pub fn next_plan(&mut self) -> Option<Box<Plan>> {
        self.build().map(|(plan, _)| plan)
    }

    /// Wie [`SongOwner::next_plan`], dazu die `TrackId` jeder Plan Spur. Der Stand wird
    /// Grundlage für den nächsten Vergleich in [`SongOwner::next_update`].
    fn build(&mut self) -> Option<(Box<Plan>, Vec<TrackId>)> {
        let snapshot = self.plan_due()?.clone();
        let timings = timings(&snapshot);
        let loader = self.sync.loader();
        let playing = snapshot.playing.map(|p| (p.tick, p.at));
        let mut plan = build_live_plan(
            self.ids.next_id(),
            loader.sample_rate(),
            &snapshot.project,
            &timings,
            |asset| loader.source(asset),
            self.heads.begin(playing, Instant::now()),
        );
        if snapshot.metronome {
            let click = Click {
                gain: snapshot.click.gain(),
                accent: snapshot.click.accent,
            };
            add_clicks(&mut plan, &snapshot.project, click);
        }
        if snapshot.click.count_in > 0 {
            let click = Click {
                gain: snapshot.click.gain(),
                accent: snapshot.click.accent,
            };
            add_count_in(&mut plan, &snapshot.project, click, snapshot.click.count_in);
        }
        let tracks = plan_track_ids(&snapshot.project);
        self.baseline = Some(snapshot);
        Some((Box::new(plan), tracks))
    }
}

/// Dauer und Ticks der Audio Dateien des Stands.
fn timings(snapshot: &SongSnapshot) -> Vec<AssetTiming> {
    (snapshot.assets.iter())
        .map(|a| AssetTiming {
            id: a.id,
            duration_seconds: a.duration_seconds,
            nominal_ticks: a.nominal_ticks,
        })
        .collect()
}

/// Wie [`spawn`], schreibt aber nach jeder Runde den Ladezustand nach `status` (siehe
/// [`LoadStatus::publish`]), erst nachdem Plan oder Live Werte an `plans` gegangen sind. Die
/// Plugins in `rack` folgen jedem Stand des Songs.
pub fn spawn_with_status(
    sample_rate: u32,
    plans: PlanOutbox,
    status: LoadStatus,
    rack: Option<Arc<PluginRack>>,
) -> std::io::Result<(ChannelSink, JoinHandle<()>)> {
    let loader = ClipLoader::new(sample_rate, DEFAULT_WORKERS)?;
    let (sink, rx) = ChannelSink::channel();
    let mut owner = SongOwner::new(loader);
    if let Some(rack) = rack {
        owner.use_rack(rack);
    }
    let thread = std::thread::Builder::new()
        .name("arpeo-song".to_string())
        .spawn(move || run(&mut owner, &rx, &plans, &status))?;
    Ok((sink, thread))
}

/// Startet den Besitzer in einem eigenen Thread mit einem Lader für die Engine Rate
/// `sample_rate`. Fertige Pläne gehen an `plans`. Der Thread endet, sobald der zurückgegebene
/// Sender und alle seine Melder ([`ChannelSink::rate_notifier`]) fallen gelassen sind.
pub fn spawn(
    sample_rate: u32,
    plans: PlanOutbox,
) -> std::io::Result<(ChannelSink, JoinHandle<()>)> {
    spawn_with_status(sample_rate, plans, LoadStatus::new(), None)
}

/// Schleife des Threads: wartet auf Nachrichten, schaut nach Ladevorgängen, solange etwas lädt,
/// schickt einen neuen Plan, sobald er fällig ist, meldet danach den Ladezustand und endet, wenn
/// alle Sender weg sind.
fn run(owner: &mut SongOwner, rx: &Receiver<SongMessage>, plans: &PlanOutbox, status: &LoadStatus) {
    loop {
        let message = if owner.sync().loader().is_idle() {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(LOAD_POLL)
        };
        let first = match message {
            Ok(message) => Some(message),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => break,
        };
        // Nur der neueste Stand zählt, jede neue Rate wird übernommen.
        let mut snapshot = None;
        for message in first
            .into_iter()
            .chain(std::iter::from_fn(|| rx.try_recv().ok()))
        {
            match message {
                SongMessage::Snapshot(newer) => snapshot = Some(newer),
                SongMessage::EngineRate(rate) => owner.set_engine_rate(rate),
            }
        }
        if let Some(snapshot) = snapshot {
            owner.receive(snapshot);
        }
        for line in owner.poll() {
            eprintln!("arpeo: Audio Datei nicht geladen: {line}");
        }
        // Ist die Brücke weg, hört niemand mehr zu, der Thread endet mit dem Sender. Die Inserts
        // vor dem Plan, damit eine neue Spur ihre Effekte mit ihrem Plan bekommt.
        if let Some(inserts) = owner.next_inserts() {
            let _ = plans.send_inserts(inserts);
        }
        if let Some(material) = owner.next_material() {
            let _ = plans.send_material(material);
        }
        if let Some(slots) = owner.next_master() {
            let _ = plans.send_master(slots);
        }
        match owner.next_update() {
            Some(SongUpdate::Plan { plan, tracks }) => {
                let _ = plans.send_plan(plan, tracks);
            }
            Some(SongUpdate::Live(values)) => {
                let _ = plans.send_live(values);
            }
            None => {}
        }
        // Erst nach dem Senden: "nichts lädt" heißt für die Oberfläche, der Plan mit allen
        // Clips ist schon unterwegs.
        let revision = owner.latest().map_or(0, |s| s.revision);
        status.publish(revision, owner.sync().loader());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use rustdaw_model::{AssetId, Project, Tick};
    use rustdaw_ui::song::publish::{AssetSource, ClickSettings};

    use crate::clip_loader::LoadState;
    use crate::clip_sync::tests::{WAIT, temp_dir, write_fixture};

    fn owner() -> SongOwner {
        SongOwner::new(ClipLoader::new(48_000, DEFAULT_WORKERS).unwrap())
    }

    fn source(id: u32, path: &Path) -> AssetSource {
        AssetSource {
            id: AssetId(id),
            path: path.to_path_buf(),
            duration_seconds: 0.01,
            nominal_ticks: Tick(10),
        }
    }

    fn snapshot(revision: u64, assets: Vec<AssetSource>) -> SongSnapshot {
        SongSnapshot {
            revision,
            project: Arc::new(Project::new("t")),
            assets,
            metronome: false,
            click: ClickSettings::default(),
            playing: None,
        }
    }

    fn ready(o: &SongOwner, id: u32) -> bool {
        matches!(
            o.sync().loader().state(AssetId(id)),
            Some(LoadState::Ready(_))
        )
    }

    #[test]
    fn a_snapshot_requests_its_files_and_drops_old_ones() {
        let dir = temp_dir("owner");
        let a = write_fixture(&dir, "a.wav", 480);
        let b = write_fixture(&dir, "b.wav", 480);
        let mut o = owner();
        assert_eq!(
            o.receive(snapshot(1, vec![source(1, &a), source(2, &b)])),
            2
        );
        assert!(o.wait_idle(WAIT).is_empty());
        assert!(ready(&o, 1) && ready(&o, 2));
        assert_eq!(o.receive(snapshot(2, vec![source(2, &b)])), 0);
        // Quelle 1 braucht der Song nicht mehr: sie liegt höchstens als warmer Puffer da und
        // geht, sobald das Budget sie braucht.
        assert!(!o.sync().loader().is_needed(AssetId(1)));
        assert!(o.sync().loader().is_needed(AssetId(2)));
        assert!(ready(&o, 2));
        assert_eq!(o.latest().map(|s| s.revision), Some(2));
    }

    #[test]
    fn the_plan_is_due_on_a_new_revision_and_on_loaded_buffers() {
        let dir = temp_dir("due");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        assert!(o.plan_due().is_none(), "vor dem ersten Stand");
        o.receive(snapshot(1, vec![source(1, &a)]));
        assert_eq!(o.plan_due().map(|s| s.revision), Some(1));
        assert!(o.plan_due().is_none());
        // Der Puffer wird bereit: die Generation steigt, der Plan ist wieder fällig.
        o.wait_idle(WAIT);
        assert_eq!(o.plan_due().map(|s| s.revision), Some(1));
        assert!(o.plan_due().is_none());
        o.receive(snapshot(2, vec![source(1, &a)]));
        assert_eq!(o.plan_due().map(|s| s.revision), Some(2));
    }

    #[test]
    fn a_missing_file_is_reported_once() {
        let dir = temp_dir("missing");
        let missing: PathBuf = dir.join("fehlt.wav");
        let mut o = owner();
        o.receive(snapshot(1, vec![source(5, &missing)]));
        assert_eq!(o.wait_idle(WAIT).len(), 1);
        o.receive(snapshot(2, vec![source(5, &missing)]));
        assert!(o.wait_idle(WAIT).is_empty());
    }

    #[test]
    fn the_thread_takes_snapshots_and_ends_with_the_sink() {
        let dir = temp_dir("thread");
        let a = write_fixture(&dir, "a.wav", 480);
        let (plans, _inbox) = crate::plan_link::plan_channel();
        let (sink, thread) = spawn(48_000, plans).unwrap();
        sink.publish(snapshot(1, vec![source(1, &a)]));
        sink.publish(snapshot(2, Vec::new()));
        drop(sink);
        thread.join().expect("Thread endet ohne Panic");
    }

    /// Stand mit einem Projekt, in dem Quelle 1 ab Tick 960 (0,5 s bei 120 BPM) eine Sekunde lang
    /// auf der ersten Spur liegt.
    fn clip_snapshot(revision: u64, path: &Path) -> SongSnapshot {
        let mut project = crate::plan_build::tests::project(120.0);
        crate::plan_build::tests::add_clip(&mut project, 0, 1, (960, 1_920, 0), 0.0);
        SongSnapshot {
            revision,
            project: Arc::new(project),
            assets: vec![AssetSource {
                id: AssetId(1),
                path: path.to_path_buf(),
                duration_seconds: 0.01,
                nominal_ticks: Tick(19),
            }],
            metronome: false,
            click: ClickSettings::default(),
            playing: None,
        }
    }

    #[test]
    fn plans_count_from_one_and_carry_the_loaded_clips() {
        let dir = temp_dir("plans");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        assert!(o.next_plan().is_none(), "vor dem ersten Stand");
        o.receive(clip_snapshot(1, &a));
        let first = o.next_plan().expect("fällig");
        assert_eq!((first.id, first.sample_rate), (1, 48_000));
        assert!(first.regions.is_empty(), "die Quelle lädt noch");
        assert_eq!(first.tracks.len(), 1);
        assert!(o.next_plan().is_none());
        o.wait_idle(WAIT);
        let second = o.next_plan().expect("die Quelle ist bereit");
        assert_eq!(second.id, 2);
        assert_eq!(second.regions.len(), 1);
        assert_eq!(second.regions[0].start_sample, 24_000);
        assert_eq!(
            second.regions[0].len_samples, 480,
            "gekürzt auf das Material"
        );
    }

    #[test]
    fn a_new_engine_reloads_at_its_rate_and_gets_a_new_plan() {
        let dir = temp_dir("rate");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        o.receive(clip_snapshot(1, &a));
        o.wait_idle(WAIT);
        assert!(o.next_plan().is_some());
        // Gleiche Rate, neue Engine: kein neues Laden, aber ein neuer Plan.
        o.set_engine_rate(48_000);
        assert_eq!(o.sync().loader().loads_started(), 1);
        let same = o.next_plan().expect("die neue Engine braucht einen Plan");
        assert_eq!(same.regions.len(), 1);
        // Andere Rate: neu laden, bis dahin ein Plan ohne Bereiche für die neue Rate.
        o.set_engine_rate(44_100);
        assert_eq!(o.sync().loader().sample_rate(), 44_100);
        let silent = o.next_plan().expect("fällig");
        assert_eq!(silent.sample_rate, 44_100);
        assert!(silent.regions.is_empty());
        o.wait_idle(WAIT);
        let reloaded = o.next_plan().expect("neu geladen");
        assert_eq!(reloaded.regions.len(), 1);
        assert_eq!(reloaded.regions[0].start_sample, 22_050);
    }

    #[test]
    fn the_thread_sends_a_plan_that_sounds_in_the_engine() {
        use rustdaw_engine::{Command, demo_engine};
        let dir = temp_dir("e2e");
        let a = write_fixture(&dir, "a.wav", 4_800);
        let (plans, mut inbox) = crate::plan_link::plan_channel();
        let (sink, thread) = spawn(48_000, plans).unwrap();
        sink.publish(clip_snapshot(1, &a));
        let deadline = std::time::Instant::now() + WAIT;
        let plan = loop {
            if let Some(plan) = inbox.take().filter(|p| !p.regions.is_empty()) {
                break plan;
            }
            assert!(std::time::Instant::now() < deadline, "kein Plan mit Clip");
            std::thread::sleep(Duration::from_millis(5));
        };
        let (mut engine, mut tx) = demo_engine(48_000.0);
        tx.set_plan(plan).unwrap();
        tx.send(Command::Play).unwrap();
        let out = crate::offline::render_aligned(&mut engine, 48_000, 30_000);
        assert!(out.left[..24_000].iter().all(|&s| s == 0.0));
        assert!(out.left[24_000] > 0.0, "der Clip beginnt bei 0,5 s");
        assert!(out.right[24_000] < 0.0);
        assert!(out.left[28_800..].iter().all(|s| s.abs() < 1e-6));
        drop(sink);
        thread.join().expect("Thread endet ohne Panic");
    }

    #[test]
    fn the_status_reports_loading_until_the_plan_with_the_clip_is_sent() {
        use rustdaw_ui::song::clip_load::{ClipLoad, ClipLoadPort};
        let dir = temp_dir("statusthread");
        let a = write_fixture(&dir, "a.wav", 4_800);
        let (plans, mut inbox) = crate::plan_link::plan_channel();
        let status = LoadStatus::new();
        let (sink, thread) = spawn_with_status(48_000, plans, status.clone(), None).unwrap();
        assert_eq!(status.snapshot().revision, 0);
        sink.publish(clip_snapshot(1, &a));
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            let loads = status.snapshot();
            if loads.revision == 1 {
                if !loads.any_loading() {
                    break;
                }
                assert_eq!(loads.entries, vec![(AssetId(1), ClipLoad::Loading)]);
            }
            assert!(std::time::Instant::now() < deadline, "lädt zu lange");
            std::thread::sleep(Duration::from_millis(1));
        }
        // Die Meldung kommt erst nach dem Senden: der neueste Plan im Kanal trägt den Clip.
        let plan = inbox.take().expect("ein Plan ist da");
        assert_eq!(plan.regions.len(), 1, "der Plan trägt den Clip");
        let version = status.version();
        // Ein Stand ohne Clip: Revision 2, nichts lädt.
        sink.publish(snapshot(2, Vec::new()));
        while status.snapshot().revision < 2 {
            assert!(std::time::Instant::now() < deadline, "keine Revision 2");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_ne!(status.version(), version);
        assert!(status.snapshot().entries.is_empty());
        drop(sink);
        thread.join().expect("Thread endet ohne Panic");
    }

    /// Verschiebt einen gestreamten Clip mitten in der Wiedergabe und vergleicht mit demselben Clip
    /// aus dem Speicher: gleich nach der Überblendung klingt die neue Stelle, ohne Lücke und bis
    /// weit hinter den Übergang vom Speicher zum Strom.
    #[test]
    fn a_moved_stream_sounds_at_once_and_joins_without_a_seam() {
        use rustdaw_engine::{Command, demo_engine};
        use rustdaw_io::{AudioBuffer, WavFormat, write_wav};
        let dir = temp_dir("umzug");
        // Jeder Frame klingt anders, eine falsche Stelle fällt auf.
        let wave = |i: usize| 0.05 + ((i * 7919) % 1000) as f32 / 4000.0;
        let buffer = AudioBuffer {
            sample_rate: 48_000,
            left: (0..48_000 * 6).map(wave).collect(),
            right: (0..48_000 * 6).map(|i| -wave(i)).collect(),
        };
        let path = dir.join("lang.wav");
        write_wav(&path, &buffer, WavFormat::Float32).unwrap();
        let at = |revision: u64, start: u64, playing: Option<u64>| {
            let mut snapshot = clip_snapshot(revision, &path);
            let mut project = (*snapshot.project).clone();
            let clip = &mut project.tracks[0].clips[0];
            (clip.start, clip.length) = (Tick(start), Tick(960 * 12));
            snapshot.project = Arc::new(project);
            snapshot.assets[0].duration_seconds = 6.0;
            snapshot.assets[0].nominal_ticks = Tick(960 * 12);
            snapshot.playing = playing.map(|tick| rustdaw_ui::song::publish::PlayPoint {
                tick: Tick(tick),
                at: Instant::now(),
            });
            snapshot
        };
        let play = |stream_seconds: f64, pace: Duration| {
            let mut loader = ClipLoader::new(48_000, DEFAULT_WORKERS).unwrap();
            loader.set_stream_threshold(stream_seconds);
            let mut o = SongOwner::new(loader);
            let (mut engine, mut tx) = demo_engine(48_000.0);
            o.receive(at(1, 0, None));
            assert!(o.wait_idle(WAIT).is_empty());
            assert!(tx.set_plan(o.next_plan().expect("Plan")).is_ok());
            engine.render(&mut [0.0; 2]);
            // Der Lese Thread füllt den Strom, dann beginnt die Wiedergabe.
            std::thread::sleep(pace * 100);
            tx.send(Command::Play).unwrap();
            let mut out = Vec::new();
            let mut render = |engine: &mut rustdaw_engine::Engine, blocks: usize, wait: bool| {
                for _ in 0..blocks {
                    let mut block = [0.0f32; 2 * 480];
                    engine.render(&mut block);
                    out.extend(block);
                    if wait {
                        std::thread::sleep(pace);
                    }
                }
            };
            render(&mut engine, 100, true);
            // Eine Sekunde ist gespielt (Tick 1920), der Clip rückt schnell zweimal weiter.
            for (revision, start, tick) in [(2, 480, 1_920), (3, 240, 1_920), (4, 240, 2_650)] {
                o.receive(at(revision, start, Some(tick)));
                assert!(tx.set_plan(o.next_plan().expect("Plan")).is_ok());
                // Schneller als der Lese Thread: hier hilft nur das Stück im Speicher.
                render(&mut engine, 8, false);
                if revision == 3 {
                    // Der nächste Edit kommt, während der Strom noch am Ende des Stücks wartet.
                    render(&mut engine, 22, true);
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
            render(&mut engine, 200, true);
            out
        };
        let memory = play(1e9, Duration::ZERO);
        let from = 2 * 480 * 100;
        assert!(memory[from..].iter().any(|v| v.abs() > 0.01));
        // Braucht der Lese Thread auf einem vollen Rechner länger, spielt die Engine langsamer.
        // Noch langsamer geht nicht: der letzte Edit käme dann nach der Frist der Köpfe.
        let mut bad = Vec::new();
        let joined = [2, 10].into_iter().any(|ms| {
            let stream = play(0.0, Duration::from_millis(ms));
            let first = memory.iter().zip(&stream).position(|(a, b)| a != b);
            bad.push(first.map(|i| i / 2 / 480));
            first.is_none()
        });
        assert!(joined, "erster Block mit Abweichung: {bad:?}");
    }

    #[test]
    fn a_midi_clip_in_a_snapshot_sounds_in_the_engine() {
        use rustdaw_engine::{Command, demo_engine};
        // MIDI Clip ab Tick 960 (0,5 s bei 120 BPM), eine Note am Clipanfang, 0,25 s lang. Ohne
        // Audio Datei ist schon der erste Plan vollständig.
        let mut project = crate::plan_build::tests::project(120.0);
        crate::plan_build::tests::add_midi_clip(
            &mut project,
            0,
            (960, 1_920, 0),
            &[(0, 480, 60, 100)],
        );
        let (plans, mut inbox) = crate::plan_link::plan_channel();
        let (sink, thread) = spawn(48_000, plans).unwrap();
        sink.publish(SongSnapshot {
            revision: 1,
            project: Arc::new(project),
            assets: Vec::new(),
            metronome: false,
            click: ClickSettings::default(),
            playing: None,
        });
        let deadline = std::time::Instant::now() + WAIT;
        let plan = loop {
            if let Some(plan) = inbox.take() {
                break plan;
            }
            assert!(std::time::Instant::now() < deadline, "kein Plan");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert_eq!(plan.notes.len(), 2, "Ein und Aus");
        let (mut engine, mut tx) = demo_engine(48_000.0);
        tx.set_plan(plan).unwrap();
        tx.send(Command::Play).unwrap();
        let out = crate::offline::render_aligned(&mut engine, 48_000, 48_000);
        let onset = out.left.iter().position(|&s| s != 0.0);
        assert!(
            onset.is_some_and(|i| (24_000..24_003).contains(&i)),
            "Beginn bei {onset:?}, erwartet 24000"
        );
        let energy: f32 = out.left[24_000..36_000].iter().map(|s| s * s).sum();
        assert!(energy > 1.0, "Energie {energy}");
        // Aus bei 36000, Release 0,15 s: ab 44000 still.
        assert!(out.left[44_000..].iter().all(|&s| s == 0.0));
        drop(sink);
        thread.join().expect("Thread endet ohne Panic");
    }

    /// Wie `clip_snapshot`, mit `edit` auf dem Projekt.
    fn edited(revision: u64, path: &Path, edit: impl FnOnce(&mut Project)) -> SongSnapshot {
        let mut s = clip_snapshot(revision, path);
        edit(Arc::make_mut(&mut s.project));
        s
    }

    fn live(update: Option<SongUpdate>) -> Vec<(usize, PlanTrackValue)> {
        match update {
            Some(SongUpdate::Live(values)) => values,
            other => panic!("Live Werte erwartet: {other:?}"),
        }
    }

    fn planned(update: Option<SongUpdate>) -> (Box<Plan>, Vec<TrackId>) {
        match update {
            Some(SongUpdate::Plan { plan, tracks }) => (plan, tracks),
            other => panic!("Plan erwartet: {other:?}"),
        }
    }

    #[test]
    fn a_new_send_builds_a_plan_and_its_level_goes_live() {
        use rustdaw_model::{Rgb, Send, Track, TrackKind};
        let dir = temp_dir("sends");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        let bus = |p: &mut Project| {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, "Hall", Rgb(1, 2, 3), TrackKind::Bus));
            id
        };
        let with_send = |p: &mut Project, db: f32| {
            let id = p
                .tracks
                .iter()
                .find(|t| t.kind == TrackKind::Bus)
                .unwrap()
                .id;
            p.tracks[0].sends[0] = Send {
                target: Some(id),
                level_db: db,
                ..Send::default()
            };
        };
        o.receive(edited(1, &a, |p| {
            bus(p);
        }));
        o.wait_idle(WAIT);
        let _ = planned(o.next_update());
        // Der Send entsteht: Plan Tausch, der Plan trägt ihn (die Edits selbst melden nichts).
        o.receive(edited(2, &a, |p| {
            bus(p);
            with_send(p, -6.0);
        }));
        let (plan, _) = planned(o.next_update());
        assert!(plan.tracks[0].sends[0].is_some());
        // Nur der Pegel: ein Live Wert.
        o.receive(edited(3, &a, |p| {
            bus(p);
            with_send(p, -12.0);
        }));
        let values = live(o.next_update());
        assert!(matches!(
            values.as_slice(),
            [(0, PlanTrackValue::SendLevel(0, l))] if (*l - 0.251).abs() < 0.01
        ));
    }

    #[test]
    fn a_mixer_change_goes_live_and_every_other_edit_builds_a_plan() {
        let dir = temp_dir("live");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        o.receive(clip_snapshot(1, &a));
        o.wait_idle(WAIT);
        let (first, tracks) = planned(o.next_update());
        assert_eq!(first.id, 1);
        let ids: Vec<TrackId> = o
            .latest()
            .unwrap()
            .project
            .tracks
            .iter()
            .map(|t| t.id)
            .collect();
        assert_eq!(tracks, ids);

        o.receive(edited(2, &a, |p| {
            p.tracks[0].volume_db = -6.0;
            p.tracks[0].mute = true;
        }));
        let values = live(o.next_update());
        assert_eq!(values.len(), 2, "{values:?}");
        assert!(values.contains(&(0, PlanTrackValue::Mute(true))));
        assert!(o.next_update().is_none());

        // Neue Revision ohne Änderung: nichts zu tun.
        o.receive(edited(3, &a, |p| {
            p.tracks[0].volume_db = -6.0;
            p.tracks[0].mute = true;
        }));
        assert!(o.next_update().is_none());

        // Ein Clip bewegt sich: ein neuer Plan, er trägt auch die Mixer Werte.
        o.receive(edited(4, &a, |p| {
            p.tracks[0].volume_db = -6.0;
            p.tracks[0].mute = true;
            p.tracks[0].clips[0].start = rustdaw_model::Tick(0);
        }));
        let (second, _) = planned(o.next_update());
        assert_eq!(second.id, 2);
        assert!(second.tracks[0].mute);
        assert_eq!(second.regions[0].start_sample, 0);
    }

    #[test]
    fn toggling_the_metronome_builds_a_plan_with_or_without_clicks() {
        let dir = temp_dir("metronome");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        o.receive(clip_snapshot(1, &a));
        o.wait_idle(WAIT);
        let (off, _) = planned(o.next_update());
        assert!(off.clicks.is_empty());

        let mut on = clip_snapshot(2, &a);
        on.metronome = true;
        o.receive(on);
        let (with, _) = planned(o.next_update());
        assert_eq!(
            with.id, 2,
            "ein Umschalten ist ein neuer Plan, kein Live Wert"
        );
        assert!(!with.clicks.is_empty());
        assert_eq!(with.clicks[0].start_sample, 0);

        o.receive(clip_snapshot(3, &a));
        let (without, _) = planned(o.next_update());
        assert!(without.clicks.is_empty());
    }

    #[test]
    fn the_count_in_setting_builds_a_plan_with_a_count_in_even_without_the_metronome() {
        let dir = temp_dir("countin");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        o.receive(clip_snapshot(1, &a));
        let (off, _) = planned(o.next_update());
        assert!(off.count_in.is_empty() && off.count_in_frames == 0);
        let mut counted = clip_snapshot(2, &a);
        counted.click.count_in = 1;
        o.receive(counted);
        let (with, _) = planned(o.next_update());
        assert_eq!(with.id, 2, "neuer Plan");
        assert!(with.count_in_frames > 0 && !with.count_in.is_empty());
        assert!(with.clicks.is_empty());
    }

    #[test]
    fn changing_the_click_volume_builds_a_new_plan() {
        let dir = temp_dir("clickvol");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        let mut on = clip_snapshot(1, &a);
        on.metronome = true;
        o.receive(on);
        let (loud, _) = planned(o.next_update());
        let mut quiet = clip_snapshot(2, &a);
        quiet.metronome = true;
        quiet.click.volume_db = -12;
        o.receive(quiet);
        let (soft, _) = planned(o.next_update());
        assert_eq!(soft.id, 2, "neue Lautstärke ist ein neuer Plan");
        assert!(soft.clicks[0].gain < loud.clicks[0].gain);
    }

    #[test]
    fn inserts_go_out_once_per_change_without_a_new_plan() {
        use rustdaw_engine::InsertKind;
        let dir = temp_dir("inserts");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        assert!(o.next_inserts().is_none(), "vor dem ersten Stand");
        o.receive(clip_snapshot(1, &a));
        o.wait_idle(WAIT);
        let first = o.next_inserts().expect("der erste Stand");
        assert!(first.iter().all(|t| t.slots.iter().all(Option::is_none)));
        let _ = planned(o.next_update());
        assert!(o.next_inserts().is_none(), "unverändert");
        // Ein EQ im Platz B: neue Inserts, aber kein neuer Plan (gehaltene Noten bleiben).
        o.receive(edited(2, &a, |p| {
            p.tracks[0].inserts[1] = rustdaw_model::Slot::Plugin {
                name: "EQ".into(),
                bypass: false,
                external: None,
            };
        }));
        let second = o.next_inserts().expect("geändert");
        assert_eq!(second[0].slots[1], Some((InsertKind::Eq, false)));
        assert!(o.next_update().is_none(), "kein Plan Tausch");
        assert!(o.next_inserts().is_none());
    }

    #[test]
    fn a_new_engine_or_new_buffers_always_get_a_plan() {
        let dir = temp_dir("liveplan");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        o.receive(clip_snapshot(1, &a));
        let (silent, _) = planned(o.next_update());
        assert!(silent.regions.is_empty(), "die Quelle lädt noch");
        // Mixer Änderung und fertiger Puffer zugleich: der Plan braucht den Puffer.
        o.receive(edited(2, &a, |p| p.tracks[0].pan = 0.5));
        o.wait_idle(WAIT);
        let (loaded, _) = planned(o.next_update());
        assert_eq!(loaded.regions.len(), 1);
        assert_eq!(loaded.tracks[0].pan, 0.5);
        // Eine neue Engine hat keinen Plan, auch eine reine Mixer Änderung baut ihn.
        o.set_engine_rate(48_000);
        o.receive(edited(3, &a, |p| p.tracks[0].pan = -0.5));
        let (fresh, _) = planned(o.next_update());
        assert_eq!(fresh.tracks[0].pan, -0.5);
    }

    #[test]
    fn the_thread_sends_mixer_changes_as_live_values() {
        let dir = temp_dir("livethread");
        let a = write_fixture(&dir, "a.wav", 480);
        let (plans, mut inbox) = crate::plan_link::plan_channel();
        let (sink, thread) = spawn(48_000, plans).unwrap();
        let (mut tx, mut rx) = rustdaw_engine::command_queue(48_000.0);
        sink.publish(clip_snapshot(1, &a));
        let deadline = std::time::Instant::now() + WAIT;
        // Warten, bis der Plan mit dem geladenen Clip da ist. Ob es davor einen Plan ohne Clip
        // gab, hängt davon ab, wie schnell der Lader ist.
        loop {
            if inbox.take().is_some_and(|p| !p.regions.is_empty()) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "kein Plan mit Clip");
            std::thread::sleep(Duration::from_millis(5));
        }
        sink.publish(edited(2, &a, |p| p.tracks[0].solo = true));
        let got = loop {
            assert_eq!(inbox.deliver(&mut tx), None, "kein neuer Plan");
            let got: Vec<_> = std::iter::from_fn(|| rx.try_recv()).collect();
            if !got.is_empty() {
                break got;
            }
            assert!(std::time::Instant::now() < deadline, "kein Live Wert");
            std::thread::sleep(Duration::from_millis(5));
        };
        assert!(
            matches!(
                got.as_slice(),
                [rustdaw_engine::Command::SetPlanTrack {
                    track: 0,
                    value: PlanTrackValue::Solo(true)
                }]
            ),
            "{got:?}"
        );
        drop(sink);
        thread.join().expect("Thread endet ohne Panic");
    }

    #[test]
    fn master_slots_are_reported_first_and_then_only_on_change() {
        use rustdaw_engine::{INSERT_SLOTS, InsertKind};
        use rustdaw_model::Slot;
        let dir = temp_dir("master");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        assert_eq!(o.next_master(), None, "vor dem ersten Stand");
        o.receive(clip_snapshot(1, &a));
        assert_eq!(o.next_master(), Some([None; INSERT_SLOTS]));
        assert_eq!(o.next_master(), None, "unverändert");
        o.receive(edited(2, &a, |p| p.tracks[0].pan = 0.5));
        assert_eq!(o.next_master(), None, "nur Mixer");
        o.receive(edited(3, &a, |p| {
            p.master_inserts[9] = Slot::Plugin {
                name: "Limiter".into(),
                bypass: true,
                external: None,
            };
        }));
        let slots = o.next_master().expect("geändert");
        assert_eq!(slots[9], Some((InsertKind::Limiter, true)));
    }

    #[test]
    fn the_thread_sends_master_inserts_to_the_engine() {
        use rustdaw_engine::{InsertKind, InsertTarget, demo_engine};
        use rustdaw_model::Slot;
        let dir = temp_dir("masterthread");
        let a = write_fixture(&dir, "a.wav", 480);
        let (plans, mut inbox) = crate::plan_link::plan_channel();
        let (sink, thread) = spawn(48_000, plans).unwrap();
        let (mut engine, mut tx) = demo_engine(48_000.0);
        sink.publish(edited(1, &a, |p| {
            p.master_inserts[2] = Slot::Plugin {
                name: "Reverb".into(),
                bypass: false,
                external: None,
            };
        }));
        let deadline = std::time::Instant::now() + WAIT;
        loop {
            inbox.deliver(&mut tx);
            engine.render(&mut [0.0; 128]);
            if engine.insert_kind(InsertTarget::Master, 2) == Some(InsertKind::Reverb) {
                break;
            }
            assert!(std::time::Instant::now() < deadline, "kein Master Insert");
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(sink);
        thread.join().expect("Thread endet ohne Panic");
    }
}
