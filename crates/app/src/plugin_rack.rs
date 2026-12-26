//! Alle Plugin Instanzen des laufenden Projekts (ADR 0057).
//!
//! Das Modell nennt je Insert Platz ein Plugin und die Kennung seiner Instanz
//! ([`rustdaw_model::PluginRef`]). [`PluginRack`] hält dazu je Instanz einen eigenen Thread, der den
//! Host Prozess startet (ADR 0023), ihn überwacht und als einziger mit ihm spricht. Der Thread
//! lebt so lange wie die Instanz, denn der Prozess stirbt mit dem Thread, der ihn startete.
//!
//! * **Bestand.** [`PluginRack::sync`] gleicht die Instanzen mit dem Stand des Songs ab, aufgerufen
//!   vom Thread des Songs. Eine Instanz, die wegfällt, sichert ihren Zustand und endet. Der
//!   Zustand bleibt im Speicher: kommt der Platz durch Rückgängig wieder, klingt er wie zuvor.
//! * **Engine.** [`PluginRack::kind`] nennt, was im Platz stecken soll, [`PluginRack::take`] liefert
//!   die Instanz dafür. Startet ein Plugin neu oder ändert es seine Latenz, wechselt die Kennung,
//!   und der Abgleich der Inserts tauscht die Instanz ([`PluginRack::revision`] zählt mit).
//! * **Zustand.** Der Thread sichert ihn, sobald das Plugin eine Änderung meldet, bei offenem
//!   Fenster auch ohne Meldung. [`PluginRack::states`] liest nur diesen Stand und wartet nie,
//!   [`PluginRack::refresh`] holt vor dem Speichern den neuesten.
//! * **Absturz.** Die Spur läuft trocken weiter. [`PluginRack::reload`] startet neu, mit dem letzten
//!   gesicherten Zustand. Von selbst geschieht das nicht: stürzt ein Plugin mit seinem Zustand
//!   ab, liefe es sonst im Kreis.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rustdaw_engine::{ExternalFx, InsertKind};
use rustdaw_model::{PluginRef, PluginState, Project, Slot, StateBlob};
use rustdaw_plugins::client::{HostCommand, HostConfig, PluginControl, spawn};
use rustdaw_plugins::control::{Caps, ParamInfo};

use crate::freeze::InsertSetting;
use crate::plugin_fx::{HostedFx, PIECE, SILENT_TOKEN, SilentInstrument};

/// Abstand der Fragen nach dem Stand eines Plugins.
const POLL: Duration = Duration::from_millis(200);
/// Abstand der Sicherungen bei offenem Fenster, auch ohne gemeldete Änderung.
const GUI_SAVE: Duration = Duration::from_secs(2);
/// Kürzester Abstand zweier Sicherungen nach gemeldeten Änderungen.
const CHANGE_SAVE: Duration = Duration::from_millis(500);
/// Frist für den Start. Große Sampler laden dabei ihre Bibliothek.
const STARTUP: Duration = Duration::from_secs(60);
/// So lange wartet das Speichern, Einfrieren und Exportieren auf die neuesten Zustände.
pub const REFRESH: Duration = Duration::from_millis(1500);
/// Frist für eine Antwort. Danach gilt das Plugin als hängend und wird beendet, deshalb lang: ein
/// Plugin darf beim Laden einer Klangbank beschäftigt sein, der Ton läuft solange weiter.
const REPLY: Duration = Duration::from_secs(60);

/// Wie es einer Instanz geht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    /// Der Host startet.
    Loading,
    /// Das Plugin spielt.
    Ready,
    /// Es ließ sich nicht starten.
    Failed(String),
    /// Es ist abgestürzt oder hing.
    Dead,
    /// Das Projekt braucht es gerade nicht, etwa weil die Spur eingefroren ist.
    Resting,
}

/// Was die Oberfläche von einer Instanz sieht.
#[derive(Clone, Debug)]
pub struct Look {
    /// Zustand.
    pub health: Health,
    /// Was das Plugin kann.
    pub caps: Caps,
    /// Seine Parameter mit Werten, ohne die versteckten.
    pub params: Arc<[ParamInfo]>,
    /// Namen der Presets, die es mitbringt.
    pub presets: Arc<[String]>,
    /// Welches davon zuletzt geladen wurde.
    pub preset: Option<usize>,
    /// Ob sein Fenster offen ist.
    pub gui_open: bool,
    /// Latenz in Frames.
    pub latency: u32,
    /// Stücke, die es im Betrieb nicht rechtzeitig fertig hatte.
    pub misses: u64,
    /// Ein Hinweis, etwa ein Fenster, das nicht aufging.
    pub note: Option<String>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            health: Health::Loading,
            caps: Caps::default(),
            params: Arc::default(),
            presets: Arc::default(),
            preset: None,
            gui_open: false,
            latency: 0,
            misses: 0,
            note: None,
        }
    }
}

#[derive(Default)]
struct Inside {
    look: Look,
    /// Kennung der Instanz, die in der Engine stecken soll, `None` bevor eine bereit ist.
    token: Option<u64>,
    /// Die fertige Instanz zu `token`, bis die Brücke sie abholt.
    fx: Option<Box<HostedFx>>,
    state: Option<StateBlob>,
}

#[derive(Default)]
struct Counters {
    /// Zählt alles, was die Engine betrifft.
    engine: AtomicU64,
    /// Zählt alles, was die Oberfläche zeigt.
    look: AtomicU64,
    /// Zählt neue Zustände.
    state: AtomicU64,
}

struct Shared {
    inside: Mutex<Inside>,
    counters: Arc<Counters>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inside> {
        lock(&self.inside)
    }

    fn update(&self, change: impl FnOnce(&mut Look)) {
        change(&mut self.lock().look);
        self.counters.look.fetch_add(1, Ordering::Release);
    }

    fn health(&self, health: Health) {
        self.update(|l| l.health = health);
    }

    fn set_state(&self, bytes: Vec<u8>) {
        let mut inside = self.lock();
        if inside.state.as_ref().is_some_and(|s| s.bytes() == bytes) {
            return;
        }
        inside.state = Some(bytes.into());
        drop(inside);
        self.counters.state.fetch_add(1, Ordering::Release);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Jede Änderung unter den Sperren ist ein einzelnes Setzen, eine Panik hinterlässt nichts Halbes.
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

enum Job {
    Param(u32, f64),
    Preset(usize),
    OpenGui(String),
    CloseGui,
    /// Neu starten, mit dem gesicherten Zustand.
    Reload,
    /// Die Engine hat eine andere Rate.
    Rate(u32),
    /// Die fertige Audio Hälfte ist vergeben, eine neue wird gebraucht (neue Engine).
    Audio,
    /// Andere Anschlüsse sind in Gebrauch.
    Connect(Connected),
    /// Zustand sichern und danach melden.
    Save(Sender<()>),
    Stop,
}

struct Worker {
    tx: Sender<Job>,
    thread: JoinHandle<()>,
    /// Die zuletzt verlangten Anschlüsse.
    connected: Connected,
    /// `Job::Stop` ist geschickt, der Thread sichert vielleicht noch.
    stopping: bool,
}

struct Entry {
    reference: PluginRef,
    shared: Arc<Shared>,
    worker: Option<Worker>,
}

struct Inner {
    rate: u32,
    entries: HashMap<u64, Entry>,
    /// Plugins, die beim Rendern in eine Datei ohne ihre Kabel spielten.
    refusals: Vec<String>,
}

/// Sucht die Datei eines Plugins, wenn sie nicht mehr dort liegt, wo das Projekt sie nennt.
pub type Finder = Box<dyn Fn(&PluginRef) -> Option<PathBuf> + Send + Sync>;

/// Die Instanzen des Projekts, siehe Moduldoku.
pub struct PluginRack {
    command: HostCommand,
    find: Finder,
    counters: Arc<Counters>,
    inner: Mutex<Inner>,
}

/// Welche Anschlüsse eines Plugins neben den Haupt Anschlüssen in Gebrauch sind. Die übrigen
/// bleiben aus: manches Plugin hört mit eingeschaltetem Sidechain nur noch auf ihn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Connected {
    /// Der Sidechain.
    pub side: bool,
    /// Mindestens ein weiterer Ausgang.
    pub outputs: bool,
}

impl Connected {
    fn apply(self, control: &mut PluginControl) -> Result<(), String> {
        let done = control.connect(self.side, self.outputs);
        done.map_err(|e| format!("Sidechain oder Ausgänge nicht verbunden: {e}"))
    }
}

/// Ein Plugin mit seinem Anzeigenamen, für Aufträge zum Rendern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedPlugin {
    /// Die Instanz im Projekt.
    pub reference: PluginRef,
    /// Name für Meldungen.
    pub name: String,
}

impl NamedPlugin {
    /// Das Plugin im Platz, `None` bei leer oder eingebaut.
    pub fn of(slot: &Slot) -> Option<Self> {
        let Slot::Plugin {
            name,
            external: Some(reference),
            ..
        } = slot
        else {
            return None;
        };
        Some(Self {
            reference: reference.clone(),
            name: name.clone(),
        })
    }

    /// Der Eintrag für einen Auftrag zum Rendern.
    pub(crate) fn setting(self, slot: usize, bypass: bool) -> InsertSetting {
        InsertSetting {
            slot,
            kind: InsertKind::External(self.reference.instance),
            bypass,
            values: Vec::new(),
            plugin: Some(self),
        }
    }
}

/// Die eigenen Instanzen eines Laufs, der in eine Datei rendert. Sie enden mit dem Wert, und der
/// Thread, der ihn hält, muss der sein, der [`OfflinePlugins::start`] rief.
pub struct OfflinePlugins<'a> {
    rack: Option<&'a PluginRack>,
    rate: u32,
    held: Vec<OfflinePlugin>,
}

impl<'a> OfflinePlugins<'a> {
    /// Noch keine Instanz.
    pub fn new(rack: Option<&'a PluginRack>, rate: u32) -> Self {
        Self {
            rack,
            rate,
            held: Vec::new(),
        }
    }

    /// Startet das Plugin mit dem Zustand der laufenden Instanz. `None`, wenn der Platz umgangen
    /// ist und nichts braucht.
    pub fn start(
        &mut self,
        plugin: &NamedPlugin,
        bypass: bool,
        connected: Connected,
    ) -> Result<Option<Box<dyn ExternalFx>>, String> {
        if bypass {
            let instrument = plugin.reference.instrument;
            return Ok(instrument.then(|| Box::new(SilentInstrument) as Box<dyn ExternalFx>));
        }
        let rack = self
            .rack
            .ok_or_else(|| format!("Plugin „{}“ ist nicht angebunden", plugin.name))?;
        let (held, fx) = rack.offline(&plugin.reference, &plugin.name, self.rate, connected)?;
        self.held.push(held);
        Ok(Some(fx))
    }

    /// Ob alle Plugins alles gerechnet haben, sonst ist das Gerenderte nicht zu gebrauchen.
    pub fn check(&self) -> Result<(), String> {
        self.held.iter().try_for_each(OfflinePlugin::check)
    }
}

/// Eine Instanz für das Rendern in eine Datei, neben der laufenden.
struct OfflinePlugin {
    name: String,
    control: PluginControl,
}

impl OfflinePlugin {
    fn check(&self) -> Result<(), String> {
        if self.control.is_dead() {
            Err(format!(
                "Plugin „{}“ ist beim Rendern abgestürzt",
                self.name
            ))
        } else if self.control.misses() > 0 {
            Err(format!("Plugin „{}“ hängt beim Rendern", self.name))
        } else {
            Ok(())
        }
    }
}

/// Alle Plugins des Projekts mit den Anschlüssen, die es braucht.
fn references(project: &Project) -> impl Iterator<Item = (&PluginRef, Connected)> {
    let on_tracks = project.tracks.iter().flat_map(|t| {
        let active = project.active_cables(t);
        let slots = t.inserts.iter().enumerate();
        slots.filter_map(move |(slot, s)| {
            let cables = active.iter().find(|(i, _)| *i == slot).map(|(_, c)| c);
            let connected = cables.map_or_else(Connected::default, |c| Connected {
                side: c.sidechain.is_some(),
                outputs: c.targets().next().is_some(),
            });
            Some((s.external()?, connected))
        })
    });
    // Am Master wirken Kabel nicht.
    let master = project.master_inserts.iter().filter_map(Slot::external);
    on_tracks.chain(master.map(|p| (p, Connected::default())))
}

impl PluginRack {
    /// Ein leeres Rack. `command` startet den Host, `find` sucht verschobene Dateien.
    pub fn new(command: HostCommand, find: Finder) -> Self {
        Self {
            command,
            find,
            counters: Arc::default(),
            inner: Mutex::new(Inner {
                rate: 48_000,
                entries: HashMap::new(),
                refusals: Vec::new(),
            }),
        }
    }

    /// Zählt Änderungen, nach denen die Inserts der Engine abzugleichen sind.
    pub fn revision(&self) -> u64 {
        self.counters.engine.load(Ordering::Acquire)
    }

    /// Zählt Änderungen, nach denen die Oberfläche neu zeichnet.
    pub fn look_revision(&self) -> u64 {
        self.counters.look.load(Ordering::Acquire)
    }

    /// Zählt neue Zustände, nach denen das Projekt ungespeichert ist.
    pub fn state_revision(&self) -> u64 {
        self.counters.state.load(Ordering::Acquire)
    }

    fn file(&self, reference: &PluginRef) -> PathBuf {
        if reference.path.is_file() {
            return reference.path.clone();
        }
        (self.find)(reference).unwrap_or_else(|| reference.path.clone())
    }

    fn entry<'a>(&self, inner: &'a mut Inner, reference: &PluginRef) -> &'a mut Entry {
        inner
            .entries
            .entry(reference.instance)
            .or_insert_with(|| Entry {
                reference: reference.clone(),
                shared: Arc::new(Shared {
                    inside: Mutex::default(),
                    counters: self.counters.clone(),
                }),
                worker: None,
            })
    }

    /// Startet, was der Song braucht und noch nicht läuft, und beendet, was er nicht mehr braucht.
    /// Kehrt sofort zurück.
    pub fn sync(&self, project: &Project) {
        let mut inner = lock(&self.inner);
        let rate = inner.rate;
        let mut wanted: Vec<u64> = Vec::new();
        for (reference, connected) in references(project) {
            wanted.push(reference.instance);
            let config = HostConfig {
                startup_timeout: STARTUP,
                reply_timeout: REPLY,
                ..HostConfig::new(
                    self.file(reference),
                    &reference.id,
                    f64::from(rate),
                    PIECE as u32,
                )
            };
            let entry = self.entry(&mut inner, reference);
            if let Some(worker) = entry
                .worker
                .as_mut()
                .filter(|w| !w.stopping && !w.thread.is_finished())
            {
                if std::mem::replace(&mut worker.connected, connected) != connected {
                    let _ = worker.tx.send(Job::Connect(connected));
                }
                continue;
            }
            // Ein beendeter Vorgänger sichert vielleicht noch, der neue Thread wartet auf ihn.
            let before = entry.worker.take().map(|w| w.thread);
            entry.shared.update(|l| *l = Look::default());
            let (tx, rx) = mpsc::channel();
            let worker = Runner {
                command: self.command.clone(),
                config,
                shared: entry.shared.clone(),
                instrument: reference.instrument,
                connected,
                rx,
                keep_state: false,
                promoted: None,
            };
            let spawned = std::thread::Builder::new()
                .name("arpeo-plugin".into())
                .spawn(move || {
                    if let Some(before) = before {
                        let _ = before.join();
                    }
                    worker.run();
                });
            match spawned {
                Ok(thread) => {
                    entry.worker = Some(Worker {
                        tx,
                        thread,
                        stopping: false,
                        connected,
                    })
                }
                Err(e) => entry.shared.health(Health::Failed(e.to_string())),
            }
            self.counters.engine.fetch_add(1, Ordering::Release);
        }
        for (instance, entry) in &mut inner.entries {
            if !wanted.contains(instance)
                && let Some(worker) = &mut entry.worker
                && !worker.stopping
            {
                // Kommt die Instanz gleich zurück, startet ein Nachfolger, statt sich auf den
                // endenden Thread zu verlassen.
                worker.stopping = true;
                let _ = worker.tx.send(Job::Stop);
            }
        }
    }

    /// Stellt alle Instanzen auf die Rate einer neuen Engine.
    pub fn set_rate(&self, rate: u32) {
        let mut inner = lock(&self.inner);
        if rate == 0 || inner.rate == rate {
            return;
        }
        inner.rate = rate;
        for entry in inner.entries.values() {
            entry.send(Job::Rate(rate));
        }
    }

    /// Was in der Engine im Platz der Instanz stecken soll, `None` für nichts: ein Effekt, der
    /// nicht bereit ist, lässt das Signal durch, ein Instrument schweigt.
    pub fn kind(&self, instance: u64) -> Option<InsertKind> {
        let inner = lock(&self.inner);
        let entry = inner.entries.get(&instance)?;
        let token = entry.shared.lock().token;
        token
            .or(entry.reference.instrument.then_some(SILENT_TOKEN))
            .map(InsertKind::External)
    }

    /// Die Instanz zu `kind` aus [`PluginRack::kind`] für die Engine. `None`, wenn sie schon
    /// vergeben ist (die Engine wurde ersetzt): dann entsteht eine neue, unter neuer Kennung.
    pub fn take(&self, instance: u64, kind: InsertKind) -> Option<Box<dyn ExternalFx>> {
        let InsertKind::External(token) = kind else {
            return None;
        };
        if token == SILENT_TOKEN {
            return Some(Box::new(SilentInstrument));
        }
        let inner = lock(&self.inner);
        let entry = inner.entries.get(&instance)?;
        let mut inside = entry.shared.lock();
        if inside.token != Some(token) {
            return None;
        }
        match inside.fx.take() {
            Some(fx) => Some(fx),
            None => {
                drop(inside);
                entry.send(Job::Audio);
                None
            }
        }
    }

    /// Was die Oberfläche von der Instanz zeigt, `None` ohne Instanz.
    pub fn look(&self, instance: u64) -> Option<Look> {
        let inner = lock(&self.inner);
        let entry = inner.entries.get(&instance)?;
        entry.worker.as_ref()?;
        Some(entry.shared.lock().look.clone())
    }

    fn send(&self, instance: u64, job: Job) {
        if let Some(entry) = lock(&self.inner).entries.get(&instance) {
            entry.send(job);
        }
    }

    /// Setzt einen Parameter.
    pub fn set_param(&self, instance: u64, id: u32, value: f64) {
        if let Some(entry) = lock(&self.inner).entries.get(&instance) {
            // Die Oberfläche zeigt den Wert sofort, der Text des Plugins folgt mit dem nächsten
            // Abruf.
            entry.shared.update(|l| {
                let mut params = l.params.to_vec();
                if let Some(p) = params.iter_mut().find(|p| p.id == id) {
                    p.value = value;
                }
                l.params = params.into();
            });
        }
        self.send(instance, Job::Param(id, value));
    }

    /// Lädt das Preset an der Stelle `index` aus [`Look::presets`].
    pub fn load_preset(&self, instance: u64, index: usize) {
        self.send(instance, Job::Preset(index));
    }

    /// Öffnet das Fenster des Plugins.
    pub fn open_gui(&self, instance: u64, title: String) {
        self.send(instance, Job::OpenGui(title));
    }

    /// Schließt das Fenster des Plugins.
    pub fn close_gui(&self, instance: u64) {
        self.send(instance, Job::CloseGui);
    }

    /// Startet das Plugin neu, mit dem letzten gesicherten Zustand.
    pub fn reload(&self, instance: u64) {
        self.send(instance, Job::Reload);
    }

    /// Holt von allen bereiten Plugins den neuesten Zustand, wartet dabei höchstens `limit`. Ein
    /// Plugin, das länger braucht, behält den zuletzt gesicherten.
    pub fn refresh(&self, limit: Duration) {
        let waiting: Vec<Receiver<()>> = lock(&self.inner)
            .entries
            .values()
            .filter(|e| e.shared.lock().look.health == Health::Ready)
            .filter_map(|e| {
                let (tx, rx) = mpsc::channel();
                e.send(Job::Save(tx)).then_some(rx)
            })
            .collect();
        let end = Instant::now() + limit;
        for rx in waiting {
            let _ = rx.recv_timeout(end.saturating_duration_since(Instant::now()));
        }
    }

    /// Die Zustände aller Instanzen, auch der beendeten. Wartet nicht.
    pub fn states(&self) -> Vec<PluginState> {
        let inner = lock(&self.inner);
        let mut states: Vec<PluginState> = inner
            .entries
            .iter()
            .filter_map(|(&instance, entry)| {
                let state = entry.shared.lock().state.clone()?;
                Some(PluginState { instance, state })
            })
            .collect();
        states.sort_by_key(|s| s.instance);
        states
    }

    /// Ein anderes Projekt mit den Zuständen aus seiner Datei. Die Instanzen des alten enden und
    /// werden vergessen. Vor dem ersten [`PluginRack::sync`] des neuen Projekts aufrufen.
    pub fn replace_states(&self, project: &Project, states: &[PluginState]) {
        let mut inner = lock(&self.inner);
        for (_, entry) in inner.entries.drain() {
            entry.send(Job::Stop);
        }
        for reference in references(project).map(|(r, _)| r) {
            let entry = self.entry(&mut inner, reference);
            entry.shared.lock().state = states
                .iter()
                .find(|s| s.instance == reference.instance)
                .map(|s| s.state.clone());
        }
        self.counters.engine.fetch_add(1, Ordering::Release);
        self.counters.state.fetch_add(1, Ordering::Release);
    }

    /// Gibt der noch nicht gestarteten Instanz `to` den Zustand von `from`, für kopierte Plätze.
    pub fn copy_state(&self, from: u64, to: &PluginRef) {
        let mut inner = lock(&self.inner);
        let state = inner
            .entries
            .get(&from)
            .and_then(|e| e.shared.lock().state.clone());
        self.entry(&mut inner, to).shared.lock().state = state;
    }

    /// Hinweise auf Plugins, die beim Rendern ihre Kabel ablehnten, seit dem letzten Aufruf.
    pub fn take_refusals(&self) -> Vec<String> {
        std::mem::take(&mut lock(&self.inner).refusals)
    }

    /// Startet eine zweite Instanz zum Rendern mit `rate`, mit dem Zustand der laufenden. Der
    /// Aufrufer ist der Thread, der rendert, und muss bis zum Ende der Instanz leben.
    fn offline(
        &self,
        reference: &PluginRef,
        name: &str,
        rate: u32,
        connected: Connected,
    ) -> Result<(OfflinePlugin, Box<dyn ExternalFx>), String> {
        let state = lock(&self.inner)
            .entries
            .get(&reference.instance)
            .and_then(|e| e.shared.lock().state.clone());
        let config = HostConfig {
            startup_timeout: STARTUP,
            reply_timeout: REPLY,
            offline: true,
            ..HostConfig::new(
                self.file(reference),
                &reference.id,
                f64::from(rate),
                PIECE as u32,
            )
        };
        let failed = |e: &dyn std::fmt::Display| format!("Plugin „{name}“ startet nicht: {e}");
        let (mut control, _) = spawn(&self.command, &config).map_err(|e| failed(&e))?;
        if let Some(state) = state {
            control
                .load_state(state.bytes())
                .map_err(|e| format!("Plugin „{name}“ nimmt seinen Zustand nicht an: {e}"))?;
        }
        if connected != Connected::default()
            && let Err(e) = connected.apply(&mut control)
        {
            let why = format!("Plugin „{name}“: {e}");
            if control.is_dead() {
                return Err(why);
            }
            // Wie live spielt es ohne die Kabel weiter.
            let refusals = &mut lock(&self.inner).refusals;
            if !refusals.contains(&why) {
                refusals.push(why);
            }
        }
        let latency = control.latency().map_err(|e| failed(&e))?;
        let fx = HostedFx::new(control.audio(), latency, reference.instrument, rate, true);
        let held = OfflinePlugin {
            name: name.to_owned(),
            control,
        };
        Ok((held, Box::new(fx)))
    }
}

impl Entry {
    /// `false`, wenn kein Thread läuft.
    fn send(&self, job: Job) -> bool {
        self.worker.as_ref().is_some_and(|w| w.tx.send(job).is_ok())
    }
}

/// Der Thread einer Instanz.
struct Runner {
    command: HostCommand,
    config: HostConfig,
    shared: Arc<Shared>,
    instrument: bool,
    connected: Connected,
    rx: Receiver<Job>,
    /// Das Plugin hat den gespeicherten Zustand abgelehnt und läuft mit seinen Standardwerten.
    /// Die dürfen ihn nicht überschreiben, bis der Nutzer etwas verstellt.
    keep_state: bool,
    /// Der Audio Thread des Hosts mit Echtzeit Priorität. Ein Neustart des Plugins im selben
    /// Prozess bringt einen neuen Thread.
    promoted: Option<u32>,
}

/// Warum der Host endet.
enum Next {
    Restart,
    /// Tot oder nicht gestartet: warten, bis jemand neu laden will.
    Wait,
    Stop,
}

impl Runner {
    fn run(mut self) {
        loop {
            self.shared.health(Health::Loading);
            let next = match self.start() {
                Ok(control) => self.serve(control),
                Err(why) => {
                    self.shared.health(Health::Failed(why));
                    Next::Wait
                }
            };
            if self.instrument {
                // Die alte Hälfte ist vergeben. Ohne neue Kennung bliebe der Platz nach einem
                // Umbau leer und das eingebaute Instrument spielte.
                let mut inside = self.shared.lock();
                inside.token = None;
                inside.fx = None;
                drop(inside);
                self.shared.counters.engine.fetch_add(1, Ordering::Release);
            }
            match next {
                Next::Restart => {}
                Next::Stop => break,
                Next::Wait => {
                    if !self.wait_for_reload() {
                        break;
                    }
                }
            }
        }
        self.shared.update(|l| {
            *l = Look {
                health: Health::Resting,
                ..Look::default()
            }
        });
        // Die Engine hält vielleicht noch die alte Hälfte, sie läuft trocken, bis sie weicht.
        let mut inside = self.shared.lock();
        inside.token = None;
        inside.fx = None;
        drop(inside);
        self.shared.counters.engine.fetch_add(1, Ordering::Release);
    }

    /// Wartet nach einem Ausfall. `false`, wenn die Instanz enden soll.
    fn wait_for_reload(&mut self) -> bool {
        loop {
            match self.rx.recv() {
                Ok(Job::Reload) => return true,
                Ok(Job::Rate(rate)) => self.config.sample_rate = f64::from(rate),
                Ok(Job::Connect(connected)) => self.connected = connected,
                Ok(Job::Stop) | Err(_) => return false,
                Ok(_) => {}
            }
        }
    }

    fn start(&mut self) -> Result<PluginControl, String> {
        let (mut control, _) = spawn(&self.command, &self.config).map_err(|e| e.to_string())?;
        let state = self.shared.lock().state.clone();
        let mut note = None;
        self.keep_state = false;
        self.promoted = None;
        if let Some(state) = state
            && let Err(e) = control.load_state(state.bytes())
        {
            if control.is_dead() {
                return Err(format!("beim Laden des Zustands: {e}"));
            }
            self.keep_state = true;
            note = Some(format!("Zustand nicht übernommen: {e}"));
        }
        if self.connected != Connected::default()
            && let Err(e) = self.connected.apply(&mut control)
        {
            if control.is_dead() {
                return Err(e);
            }
            note = Some(e);
        }
        let status = control.status().map_err(|e| e.to_string())?;
        let params = control.params().map_err(|e| e.to_string())?;
        self.promote(&control);
        self.publish(&control, status.latency);
        self.shared.update(|l| {
            *l = Look {
                health: Health::Ready,
                caps: control.caps(),
                params: visible(params),
                presets: Arc::default(),
                preset: None,
                gui_open: status.gui_open,
                latency: status.latency,
                misses: 0,
                note,
            }
        });
        Ok(control)
    }

    /// Gibt dem Audio Thread des Hosts Echtzeit Priorität. Ohne sie verpasst er unter Last Fristen,
    /// spielt aber.
    fn promote(&mut self, control: &PluginControl) {
        let tid = control.audio_thread();
        if tid.is_none() || tid == self.promoted {
            return;
        }
        self.promoted = tid;
        #[cfg(feature = "audio")]
        if let Some(tid) = tid
            && let Err(why) = crate::rt_priority::promote_other(
                control.pid(),
                tid,
                self.config.sample_rate as u32,
                self.config.max_frames,
            )
        {
            eprintln!("arpeo: keine Echtzeit Priorität für ein Plugin ({why})");
        }
    }

    /// Legt eine neue Audio Hälfte bereit, die Engine tauscht sie beim nächsten Abgleich ein.
    fn publish(&self, control: &PluginControl, latency: u32) {
        let rate = self.config.sample_rate as u32;
        let fx = Box::new(HostedFx::new(
            control.audio(),
            latency,
            self.instrument,
            rate,
            false,
        ));
        let mut inside = self.shared.lock();
        inside.token = Some(fx.token());
        inside.fx = Some(fx);
        drop(inside);
        self.shared.counters.engine.fetch_add(1, Ordering::Release);
    }

    fn save(&self, control: &mut PluginControl) {
        if control.caps().state
            && !self.keep_state
            && let Ok(bytes) = control.save_state()
        {
            self.shared.set_state(bytes);
        }
    }

    fn refresh_params(&self, control: &mut PluginControl) {
        if let Ok(params) = control.params() {
            let params = visible(params);
            if self.shared.lock().look.params != params {
                self.shared.update(|l| l.params = params);
            }
        }
    }

    /// Bedient den laufenden Host, bis er endet oder enden soll.
    fn serve(&mut self, mut control: PluginControl) -> Next {
        let mut poll = Instant::now() + POLL;
        let mut saved = Instant::now();
        let mut unsaved = false;
        // Das Fenster ging zu, der letzte Stand darin ist noch zu sichern.
        let mut gui_open = false;
        let mut searched = false;
        let next = loop {
            let wait = poll.saturating_duration_since(Instant::now());
            match self.rx.recv_timeout(wait) {
                Ok(Job::Param(id, value)) => {
                    // Einen gezogenen Regler sieht die Oberfläche schon, hier zählt nur das Plugin.
                    if control.set_param(id, value).is_ok() {
                        unsaved = true;
                        self.keep_state = false;
                    }
                }
                Ok(Job::Preset(index)) => {
                    let loaded = control.load_preset(index);
                    if loaded.is_ok() {
                        unsaved = true;
                        self.keep_state = false;
                        self.refresh_params(&mut control);
                    }
                    self.shared.update(|l| {
                        l.note = match loaded {
                            Ok(()) => {
                                l.preset = Some(index);
                                None
                            }
                            Err(e) => Some(format!("Preset nicht geladen: {e}")),
                        };
                    });
                }
                Ok(Job::OpenGui(title)) => {
                    let opened = control.open_gui(&title);
                    self.shared.update(|l| {
                        l.gui_open = opened.is_ok();
                        l.note = opened.err().map(|e| format!("Fenster nicht geöffnet: {e}"));
                    });
                }
                Ok(Job::CloseGui) => {
                    let _ = control.close_gui();
                }
                Ok(Job::Audio) => {
                    let latency = self.shared.lock().look.latency;
                    self.publish(&control, latency);
                }
                Ok(Job::Connect(connected)) => {
                    self.connected = connected;
                    let failed = connected.apply(&mut control).err();
                    self.shared.update(|l| l.note = failed);
                }
                Ok(Job::Save(done)) => {
                    self.save(&mut control);
                    let _ = done.send(());
                }
                Ok(Job::Reload) => {
                    self.save(&mut control);
                    break Next::Restart;
                }
                Ok(Job::Rate(rate)) => {
                    self.save(&mut control);
                    self.config.sample_rate = f64::from(rate);
                    break Next::Restart;
                }
                Ok(Job::Stop) | Err(RecvTimeoutError::Disconnected) => {
                    self.save(&mut control);
                    break Next::Stop;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            if control.is_dead() {
                self.shared.update(|l| {
                    l.health = Health::Dead;
                    l.gui_open = false;
                });
                return Next::Wait;
            }
            if Instant::now() < poll {
                continue;
            }
            // Erst wenn nichts mehr ansteht: das Plugin spielt schon, die Suche kann dauern.
            if !std::mem::replace(&mut searched, true)
                && let Ok(presets) = control.presets()
            {
                self.shared.update(|l| l.presets = presets.into());
            }
            poll = Instant::now() + POLL;
            let Ok(status) = control.status() else {
                continue;
            };
            let old = self.shared.lock().look.clone();
            let misses = control.misses();
            if (old.gui_open, old.misses) != (status.gui_open, misses) {
                self.shared.update(|l| {
                    l.gui_open = status.gui_open;
                    l.misses = misses;
                });
            }
            if old.latency != status.latency {
                self.shared.update(|l| l.latency = status.latency);
                self.publish(&control, status.latency);
            }
            let closed = std::mem::replace(&mut gui_open, status.gui_open) && !status.gui_open;
            if status.changed && status.gui_open {
                self.keep_state = false;
            }
            self.promote(&control);
            unsaved |= status.changed || closed;
            let since = saved.elapsed();
            if (unsaved && since >= CHANGE_SAVE) || (gui_open && since >= GUI_SAVE) {
                self.refresh_params(&mut control);
                self.save(&mut control);
                saved = Instant::now();
                unsaved = false;
            }
        };
        control.shutdown();
        next
    }
}

fn visible(mut params: Vec<ParamInfo>) -> Arc<[ParamInfo]> {
    params.retain(|p| !p.hidden);
    params.into()
}
