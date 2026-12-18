//! Lader für die Wiedergabe von Audio Clips (ADR 0019, Schritt 4, Seite der app).
//!
//! [`ClipLoader`] macht aus importierten Dateien fertige Puffer für den Wiedergabeplan: Er
//! nimmt Aufträge an (`AssetId` und Pfad), dekodiert sie in eigenen Lader Threads mit
//! [`rustdaw_io::load_audio`] auf die Rate der Engine und hält das Ergebnis als
//! `Arc<ClipAudio>`, also schon im Format des Plans der Engine. Jede Quelle wird einmal geladen,
//! einmal gewandelt (im Lader Thread) und von allen Bereichen und allen Plänen geteilt, ein neuer
//! Plan kopiert kein Audio.
//!
//! Threads und Besitz:
//!
//! * Der Besitzer (später der Plan Bauer der app) ruft [`ClipLoader::request`] und
//!   [`ClipLoader::poll`]. Beides kehrt sofort zurück, dekodiert wird nur in den Lader Threads.
//!   Nie im UI Thread, nie im Audio Thread.
//! * Mit dem Audio Thread teilt der Lader nichts. Die Engine sieht die Puffer nur als `Arc` in
//!   einem Plan, der über einen Ring kommt und über einen Rückgabe Ring freigegeben wird.
//! * Die Zuordnung `AssetId` zu Puffer liegt nur beim Besitzer, ohne Sperre. Lader Threads
//!   bekommen Aufträge über einen Kanal und melden Ergebnisse über einen zweiten. Die einzige
//!   Sperre schützt die gemeinsame Auftragswarteschlange der Lader Threads untereinander.
//!
//! Jeder Auftrag trägt eine Nummer. Ein Ergebnis zählt nur, wenn der Eintrag noch auf diese
//! Nummer wartet. So verfallen Ergebnisse für einen alten Pfad, eine alte Rate oder einen
//! entfernten Eintrag still.
//!
//! Speicher: Der Lader meldet die Größe je Quelle ([`ClipLoader::bytes`]) und die Summe
//! ([`ClipLoader::total_bytes`]). Dafür gibt es ein Budget ([`DEFAULT_BUDGET_MB`], Issue #303):
//!
//! * Quellen, die der Song nicht mehr braucht ([`ClipLoader::release_unused`]), bleiben als
//!   warmer Puffer liegen, damit Undo und Redo nicht neu dekodieren. Zählt die Summe über das
//!   Budget, lässt der Lader die am längsten ungenutzten dieser Puffer los (LRU). Sein `Arc`
//!   fällt weg, ein Plan, der den Puffer noch hält, bleibt gültig. Wird die Quelle wieder
//!   verlangt, lädt sie neu.
//! * Puffer, die der Song braucht, gibt der Lader nie frei. Passt eine solche Quelle nicht mehr
//!   ins Budget, lädt sie stattdessen über den Strompfad (wie lange Dateien) und belegt kaum
//!   Speicher. Nur Dateien, die sich nicht streamen lassen, dürfen das Budget überschreiten.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustdaw_engine::{ClipAudio, StreamCell};
use rustdaw_io::{
    DiskStream, MAX_SAMPLE_RATE, MIN_SAMPLE_RATE, default_max_frames, load_audio_limited,
};

use crate::stream_source::{StreamInfo, open_region};
use rustdaw_model::AssetId;

/// Anzahl der Lader Threads, wenn die app nichts anderes wählt.
pub const DEFAULT_WORKERS: usize = 2;

/// Standard für das Speicherbudget der geladenen Puffer in MB (1 MB = 1024 * 1024 Bytes).
pub const DEFAULT_BUDGET_MB: usize = 1024;

/// Bytes je Frame eines Puffers (zwei Kanäle `f32`).
const BYTES_PER_FRAME: u64 = 2 * std::mem::size_of::<f32>() as u64;

/// Ab dieser Länge in Sekunden wird eine Datei (WAV, FLAC, MP3, OGG) gestreamt
/// statt ganz dekodiert (ADR 0026, Nachträge).
pub const DEFAULT_STREAM_SECONDS: f64 = 60.0;

/// Zustand einer Quelle im Lader.
#[derive(Clone, Debug)]
pub enum LoadState {
    /// Auftrag läuft oder wartet. Der Bereich im Plan spielt so lange Stille.
    Loading,
    /// Dekodiert, auf die Rate des Laders gewandelt und fertig für den Plan.
    Ready(Arc<ClipAudio>),
    /// Lange Datei in der Engine Rate: nicht dekodiert, jeder Bereich legt beim Planbau seinen
    /// Strom an ([`Source::open`]), geöffnet und gelesen wird erst, wenn die Engine ihn braucht.
    Streamed(StreamInfo),
    /// Laden ist gescheitert, mit lesbarem Grund. Bleibt so, bis Pfad oder Rate wechseln oder
    /// der Eintrag entfernt wird.
    Failed(String),
}

impl LoadState {
    /// Ob die Quelle für den Plan bereit ist, im Speicher oder als Strom.
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready(_) | Self::Streamed(_))
    }
}

/// Quelle eines Bereichs im Plan: ein geteilter Puffer oder eine Datei zum Streamen.
#[derive(Clone, Debug)]
pub enum Source {
    Memory(Arc<ClipAudio>),
    Stream(StreamInfo),
}

impl Source {
    /// Länge in Frames.
    pub fn len(&self) -> u64 {
        match self {
            Self::Memory(a) => a.len() as u64,
            Self::Stream(i) => i.frames,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Das Audio für einen Bereich, der bei Frame `offset` der Quelle beginnt. Ein Puffer wird
    /// geteilt, ein Strom je Bereich neu angelegt, aufgeschoben und ohne die Datei zu öffnen
    /// (Steuerseite, nicht der Audio Thread). `None`, wenn es die Datei nicht mehr gibt: der
    /// Bereich spielt dann Stille.
    pub fn open(&self, offset: u64) -> Option<(Arc<ClipAudio>, Option<StreamCell>)> {
        match self {
            Self::Memory(a) => Some((Arc::clone(a), None)),
            Self::Stream(info) => open_region(info, offset).map(|(a, c)| (a, Some(c))),
        }
    }
}

impl Source {
    /// Liest `frames` Frames ab Frame `from` der Quelle für den Schleifen Kopf (ADR 0031).
    /// Nur Ströme haben einen Kopf, ein Puffer liegt schon ganz im Speicher: dann `None`, wie
    /// bei einer Datei, die sich nicht lesen lässt.
    pub fn read_head(&self, from: u64, frames: usize) -> Option<(Vec<f32>, Vec<f32>)> {
        match self {
            Self::Memory(_) => None,
            Self::Stream(info) => {
                rustdaw_io::read_span_resampled(&info.path, info.rate, from, frames).ok()
            }
        }
    }
}

/// Ergebnis eines Auftrags, wie [`ClipLoader::poll`] es meldet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// Bereit, mit der Größe des Puffers in Bytes.
    Ready { bytes: usize },
    /// Gescheitert, mit Grund.
    Failed(String),
}

/// Meldung über eine Quelle, deren Zustand sich geändert hat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadEvent {
    pub asset: AssetId,
    pub outcome: LoadOutcome,
}

struct Entry {
    path: PathBuf,
    ticket: u64,
    state: LoadState,
    /// Zeitpunkt der letzten Nutzung (Wert der Uhr des Laders), für die LRU Freigabe.
    last_used: AtomicU64,
    /// Der Auftrag lädt auf jeden Fall über den Strom, wenn die Datei sich streamen lässt. Ein
    /// Puffer wird dann auch über dem Budget angenommen, mehr lässt sich nicht tun.
    forced: bool,
}

struct Job {
    /// Ab dieser Länge in Frames streamt eine passende WAV Datei.
    stream_above: u64,
    asset: AssetId,
    path: PathBuf,
    rate: u32,
    ticket: u64,
}

struct Done {
    asset: AssetId,
    ticket: u64,
    result: Result<Loaded, String>,
}

enum Loaded {
    Memory(ClipAudio),
    Stream(StreamInfo),
}

/// Lädt Quellen im Hintergrund und hält sie als geteilte Puffer bereit.
///
/// Wird der Lader fallen gelassen, beenden die Lader Threads ihren laufenden Auftrag und dann
/// sich selbst. Es wird nicht auf sie gewartet.
pub struct ClipLoader {
    rate: u32,
    /// Rate, die die Lader Threads sehen, damit sie veraltete Aufträge überspringen.
    shared_rate: Arc<AtomicU32>,
    jobs: Sender<Job>,
    done: Receiver<Done>,
    entries: HashMap<AssetId, Entry>,
    next_ticket: u64,
    generation: u64,
    loads_started: u64,
    stream_seconds: f64,
    /// Obergrenze der Summe aller Puffer in Bytes.
    budget_bytes: usize,
    /// Quellen, die der Song braucht. `None`: alle Einträge (bis zum ersten
    /// [`ClipLoader::release_unused`]).
    needed: Option<HashSet<AssetId>>,
    /// Uhr für `last_used`, zählt bei jeder Nutzung.
    clock: AtomicU64,
    /// Anzahl der Puffer, die das Budget freigegeben hat.
    evictions: u64,
    /// Anzahl der Quellen, die wegen des Budgets über den Strom laden.
    budget_streams: u64,
}

impl ClipLoader {
    /// Lader für die Engine Rate `sample_rate` mit `workers` Lader Threads (mindestens einem).
    ///
    /// Fehler nur, wenn kein einziger Thread startet.
    pub fn new(sample_rate: u32, workers: usize) -> std::io::Result<Self> {
        let (jobs, job_rx) = mpsc::channel::<Job>();
        let (done_tx, done) = mpsc::channel::<Done>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        let shared_rate = Arc::new(AtomicU32::new(sample_rate));
        let mut started = 0;
        let mut last_err = None;
        for index in 0..workers.max(1) {
            let job_rx = Arc::clone(&job_rx);
            let done_tx = done_tx.clone();
            let shared_rate = Arc::clone(&shared_rate);
            let spawned = std::thread::Builder::new()
                .name(format!("arpeo-clip-loader-{index}"))
                .spawn(move || worker(&job_rx, &done_tx, &shared_rate));
            match spawned {
                Ok(_) => started += 1,
                Err(err) => last_err = Some(err),
            }
        }
        if started == 0 {
            return Err(last_err.unwrap_or_else(|| std::io::Error::other("kein Lader Thread")));
        }
        Ok(Self {
            rate: sample_rate,
            shared_rate,
            jobs,
            done,
            entries: HashMap::new(),
            next_ticket: 0,
            generation: 0,
            loads_started: 0,
            stream_seconds: DEFAULT_STREAM_SECONDS,
            budget_bytes: DEFAULT_BUDGET_MB * 1024 * 1024,
            needed: None,
            clock: AtomicU64::new(0),
            evictions: 0,
            budget_streams: 0,
        })
    }

    /// Setzt das Budget in Bytes und gibt sofort frei, was darüber liegt (nur Puffer, die der
    /// Song nicht braucht). Gilt für Aufträge ab jetzt auch für die Wahl des Strompfads.
    pub fn set_budget_bytes(&mut self, bytes: usize) {
        self.budget_bytes = bytes;
        self.evict_over_budget();
    }

    /// Wie [`ClipLoader::set_budget_bytes`], in MB.
    pub fn set_budget_mb(&mut self, megabytes: usize) {
        self.set_budget_bytes(megabytes.saturating_mul(1024 * 1024));
    }

    /// Das Budget in Bytes.
    pub fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    /// Anzahl der Puffer, die der Lader wegen des Budgets losgelassen hat.
    pub fn evictions(&self) -> u64 {
        self.evictions
    }

    /// Anzahl der Quellen, die wegen des Budgets über den Strom geladen wurden statt in den
    /// Speicher.
    pub fn budget_streams(&self) -> u64 {
        self.budget_streams
    }

    /// Ob der Song die Quelle braucht. Ein Eintrag, der nur noch als warmer Puffer liegt, ist
    /// es nicht. Ohne Eintrag `false`.
    pub fn is_needed(&self, asset: AssetId) -> bool {
        self.entries.contains_key(&asset) && self.needed_now(asset)
    }

    /// Meldet, welche Quellen der Song jetzt braucht. Einträge, die nicht dazugehören und noch
    /// keinen Puffer halten (laden, gescheitert, gestreamt), entfallen. Fertige Puffer bleiben
    /// als warmer Puffer liegen und werden erst bei Überschreitung des Budgets freigegeben, die
    /// am längsten ungenutzten zuerst. Eine warme Quelle, die wieder gebraucht wird, steht dem
    /// Plan ohne neues Dekodieren zur Verfügung.
    pub fn release_unused(&mut self, needed: HashSet<AssetId>) {
        let mut changed = false;
        // Wieder gebrauchte warme Puffer gehören neu in den Plan.
        for (asset, entry) in &self.entries {
            if matches!(entry.state, LoadState::Ready(_))
                && needed.contains(asset)
                && !self.needed_now(*asset)
            {
                changed = true;
            }
        }
        self.entries.retain(|asset, entry| {
            needed.contains(asset) || matches!(entry.state, LoadState::Ready(_))
        });
        self.needed = Some(needed);
        if changed {
            self.generation += 1;
        }
        self.evict_over_budget();
    }

    /// Länge in Sekunden, ab der eine Datei gestreamt wird. Gilt für
    /// Aufträge ab jetzt. `0` streamt jede solche Datei, ein sehr großer Wert schaltet es ab.
    pub fn set_stream_threshold(&mut self, seconds: f64) {
        self.stream_seconds = if seconds.is_nan() {
            0.0
        } else {
            seconds.max(0.0)
        };
    }

    /// Rate, auf die alle Puffer gewandelt werden.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Verlangt die Quelle `asset` aus `path`. Kehrt sofort zurück.
    ///
    /// Gibt es den Eintrag schon mit demselben Pfad (wartend, bereit oder gescheitert), passiert
    /// nichts und das Ergebnis ist `false`. Ein neuer Pfad für dieselbe Kennung lädt neu, der
    /// alte Puffer fällt sofort weg.
    pub fn request(&mut self, asset: AssetId, path: impl AsRef<Path>) -> bool {
        let path = path.as_ref();
        if let Some(entry) = self.entries.get(&asset) {
            if entry.path == path {
                entry.last_used.store(self.tick(), Ordering::Relaxed);
                return false;
            }
            if entry.state.is_ready() {
                self.generation += 1;
            }
        }
        self.submit(asset, path.to_path_buf());
        true
    }

    /// Wechselt die Ziel Rate. Alle Einträge laden neu, bereite Puffer fallen sofort weg (ihre
    /// Bereiche spielen Stille, bis die neuen da sind, ADR 0019 Antwort 4). Gleiche Rate oder 0
    /// ändern nichts, das Ergebnis sagt, ob neu geladen wird.
    pub fn set_sample_rate(&mut self, sample_rate: u32) -> bool {
        if sample_rate == 0 || sample_rate == self.rate {
            return false;
        }
        self.rate = sample_rate;
        self.shared_rate.store(sample_rate, Ordering::Relaxed);
        // Warme Puffer in der alten Rate sind wertlos, sie laden nicht neu.
        if let Some(needed) = &self.needed {
            self.entries.retain(|asset, _| needed.contains(asset));
        }
        let mut reload: Vec<(AssetId, PathBuf)> = Vec::with_capacity(self.entries.len());
        let mut dropped_ready = false;
        for (asset, entry) in &self.entries {
            dropped_ready |= entry.state.is_ready();
            reload.push((*asset, entry.path.clone()));
        }
        if dropped_ready {
            self.generation += 1;
        }
        for (asset, path) in reload {
            self.submit(asset, path);
        }
        true
    }

    /// Behält nur die Einträge, für die `keep` wahr ist, etwa die Quellen, die das Projekt noch
    /// nutzt. Laufende Aufträge entfernter Einträge verfallen.
    pub fn retain(&mut self, mut keep: impl FnMut(AssetId) -> bool) {
        let mut dropped_ready = false;
        self.entries.retain(|asset, entry| {
            let kept = keep(*asset);
            if !kept {
                dropped_ready |= entry.state.is_ready();
            }
            kept
        });
        if dropped_ready {
            self.generation += 1;
        }
    }

    /// Holt fertige Ergebnisse ab, ohne zu warten, und meldet jede Quelle, die bereit oder
    /// gescheitert ist. Veraltete Ergebnisse fehlen in der Liste.
    pub fn poll(&mut self) -> Vec<LoadEvent> {
        let mut events = Vec::new();
        while let Ok(done) = self.done.try_recv() {
            if let Some(event) = self.apply(done) {
                events.push(event);
            }
        }
        events
    }

    /// Wie [`ClipLoader::poll`], wartet aber, bis nichts mehr lädt oder `timeout` um ist. Für
    /// Tests und den Offline Render, nie im UI Thread.
    pub fn wait_idle(&mut self, timeout: Duration) -> Vec<LoadEvent> {
        let deadline = Instant::now() + timeout;
        let mut events = self.poll();
        while !self.is_idle() {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.done.recv_timeout(left) {
                Ok(done) => events.extend(self.apply(done)),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
        }
        events
    }

    /// Zustand der Quelle, `None` ohne Eintrag.
    pub fn state(&self, asset: AssetId) -> Option<&LoadState> {
        self.entries.get(&asset).map(|e| &e.state)
    }

    /// Alle Einträge mit ihrem Zustand, in beliebiger Reihenfolge.
    pub fn states(&self) -> impl Iterator<Item = (AssetId, &LoadState)> {
        self.entries.iter().map(|(asset, e)| (*asset, &e.state))
    }

    /// Der Puffer, falls die Quelle bereit ist. Ein Klon des `Arc`, für den Plan.
    pub fn buffer(&self, asset: AssetId) -> Option<Arc<ClipAudio>> {
        match self.state(asset)? {
            LoadState::Ready(buffer) => {
                self.touch(asset);
                Some(Arc::clone(buffer))
            }
            _ => None,
        }
    }

    /// Die Quelle für den Plan: Puffer oder Strom, falls bereit.
    pub fn source(&self, asset: AssetId) -> Option<Source> {
        match self.state(asset)? {
            LoadState::Ready(buffer) => {
                self.touch(asset);
                Some(Source::Memory(Arc::clone(buffer)))
            }
            LoadState::Streamed(info) => Some(Source::Stream(info.clone())),
            _ => None,
        }
    }

    /// Größe des Puffers in Bytes, falls die Quelle bereit ist.
    pub fn bytes(&self, asset: AssetId) -> Option<usize> {
        self.buffer(asset).map(|b| buffer_bytes(&b))
    }

    /// Summe der Bytes aller bereiten Quellen. Puffer, die nur noch ein alter Plan hält, zählen
    /// nicht.
    pub fn total_bytes(&self) -> usize {
        self.entries
            .values()
            .filter_map(|e| match &e.state {
                LoadState::Ready(buffer) => Some(buffer_bytes(buffer)),
                _ => None,
            })
            .sum()
    }

    /// Anzahl der Einträge, die noch laden.
    pub fn pending(&self) -> usize {
        self.entries
            .values()
            .filter(|e| matches!(e.state, LoadState::Loading))
            .count()
    }

    /// Ob nichts mehr lädt.
    pub fn is_idle(&self) -> bool {
        self.pending() == 0
    }

    /// Zähler, der steigt, sobald sich die Menge der bereiten Puffer ändert oder ein Fehler
    /// dazukommt: bereit, gescheitert, ein bereiter Puffer entfernt oder ersetzt. Ein neuer
    /// wartender Eintrag zählt nicht, er ändert am Plan nichts. Weicht der Wert vom Stand des
    /// letzten Plans ab, baut die app den Plan neu.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Anzahl der bisher abgeschickten Aufträge, auch der verfallenen.
    pub fn loads_started(&self) -> u64 {
        self.loads_started
    }

    fn tick(&self) -> u64 {
        self.clock.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn touch(&self, asset: AssetId) {
        if let Some(entry) = self.entries.get(&asset) {
            entry.last_used.store(self.tick(), Ordering::Relaxed);
        }
    }

    fn needed_now(&self, asset: AssetId) -> bool {
        self.needed.as_ref().is_none_or(|n| n.contains(&asset))
    }

    /// Bytes der Puffer, die der Song braucht (die sich nicht freigeben lassen), ohne `except`.
    fn pinned_bytes(&self, except: AssetId) -> usize {
        self.entries
            .iter()
            .filter(|(asset, _)| **asset != except && self.needed_now(**asset))
            .map(|(_, e)| match &e.state {
                LoadState::Ready(buffer) => buffer_bytes(buffer),
                _ => 0,
            })
            .sum()
    }

    /// Gibt warme Puffer frei, die am längsten ungenutzt sind, bis die Summe im Budget liegt.
    /// Was der Song braucht, bleibt, auch über dem Budget.
    fn evict_over_budget(&mut self) {
        let mut total = self.total_bytes();
        if total <= self.budget_bytes {
            return;
        }
        let mut warm: Vec<(u64, AssetId, usize)> = self
            .entries
            .iter()
            .filter(|(asset, _)| !self.needed_now(**asset))
            .filter_map(|(asset, e)| match &e.state {
                LoadState::Ready(buffer) => Some((
                    e.last_used.load(Ordering::Relaxed),
                    *asset,
                    buffer_bytes(buffer),
                )),
                _ => None,
            })
            .collect();
        warm.sort_unstable();
        for (_, asset, bytes) in warm {
            if total <= self.budget_bytes {
                break;
            }
            self.entries.remove(&asset);
            total -= bytes;
            self.evictions += 1;
        }
    }

    /// Frames, ab denen ein neuer Auftrag für `asset` streamt: die Stromschwelle, bei knappem
    /// Budget weniger. Warme Puffer zählen als frei, sie gehen dafür weg.
    fn stream_above_for(&self, asset: AssetId, forced: bool) -> u64 {
        if forced {
            return 0;
        }
        let by_time = (self.stream_seconds * f64::from(self.rate)) as u64;
        let free = self.budget_bytes.saturating_sub(self.pinned_bytes(asset)) as u64;
        by_time.min(free / BYTES_PER_FRAME)
    }

    fn submit(&mut self, asset: AssetId, path: PathBuf) {
        self.submit_with(asset, path, false);
    }

    fn submit_with(&mut self, asset: AssetId, path: PathBuf, forced: bool) {
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        self.loads_started += 1;
        let job = Job {
            stream_above: self.stream_above_for(asset, forced),
            asset,
            path: path.clone(),
            rate: self.rate,
            ticket,
        };
        let state = match self.jobs.send(job) {
            Ok(()) => LoadState::Loading,
            Err(_) => {
                self.generation += 1;
                LoadState::Failed("kein Lader Thread".to_string())
            }
        };
        self.entries.insert(
            asset,
            Entry {
                path,
                ticket,
                state,
                last_used: AtomicU64::new(self.tick()),
                forced,
            },
        );
    }

    fn apply(&mut self, done: Done) -> Option<LoadEvent> {
        let entry = self.entries.get(&done.asset)?;
        if entry.ticket != done.ticket || !matches!(entry.state, LoadState::Loading) {
            return None;
        }
        let forced = entry.forced;
        let path = entry.path.clone();
        if let Ok(Loaded::Memory(buffer)) = &done.result {
            let bytes = buffer_bytes(buffer);
            // Warme Puffer weichen dem neuen. Reicht das nicht und lässt sich die Quelle
            // streamen, lädt sie noch einmal über den Strom, statt das Budget zu sprengen.
            let pinned = self.pinned_bytes(done.asset);
            if !forced && pinned.saturating_add(bytes) > self.budget_bytes {
                self.budget_streams += 1;
                self.submit_with(done.asset, path, true);
                return None;
            }
        }
        let entry = self.entries.get_mut(&done.asset)?;
        let outcome = match done.result {
            Ok(Loaded::Memory(buffer)) => {
                let bytes = buffer_bytes(&buffer);
                entry.state = LoadState::Ready(Arc::new(buffer));
                LoadOutcome::Ready { bytes }
            }
            Ok(Loaded::Stream(info)) => {
                entry.state = LoadState::Streamed(info);
                LoadOutcome::Ready { bytes: 0 }
            }
            Err(reason) => {
                entry.state = LoadState::Failed(reason.clone());
                LoadOutcome::Failed(reason)
            }
        };
        entry.last_used.store(
            self.clock.fetch_add(1, Ordering::Relaxed) + 1,
            Ordering::Relaxed,
        );
        self.generation += 1;
        self.evict_over_budget();
        Some(LoadEvent {
            asset: done.asset,
            outcome,
        })
    }
}

/// Bytes der Samples beider Kanäle.
fn buffer_bytes(buffer: &ClipAudio) -> usize {
    (buffer.left().len() + buffer.right().len()) * std::mem::size_of::<f32>()
}

/// Schleife eines Lader Threads: holt Aufträge, bis der Lader fallen gelassen wird.
fn worker(jobs: &Mutex<Receiver<Job>>, done: &Sender<Done>, rate: &AtomicU32) {
    loop {
        // Die Sperre gilt nur für das Abholen, nicht für das Dekodieren.
        let job = {
            let rx = jobs.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            rx.recv()
        };
        let Ok(job) = job else { return };
        // Seit dem Auftrag hat die Rate gewechselt: der Eintrag hat schon einen neuen Auftrag.
        if job.rate != rate.load(Ordering::Relaxed) {
            continue;
        }
        let result = decode(&job.path, job.rate, job.stream_above);
        let sent = done.send(Done {
            asset: job.asset,
            ticket: job.ticket,
            result,
        });
        if sent.is_err() {
            return;
        }
    }
}

/// Dekodiert eine Datei. Eine Panik im Dekoder wird zum Fehler, damit der Eintrag nicht ewig
/// wartet und der Thread weiterläuft.
fn decode(path: &Path, rate: u32, stream_above: u64) -> Result<Loaded, String> {
    // Lange Dateien bleiben auf der Platte, auch mit anderer Rate (der Strom wandelt im Lese
    // Thread). Die Länge zählt in Frames der Engine Rate. Eine Panik im Dekoder beim Lesen des
    // Kopfes zählt wie eine Datei, die nicht streamt.
    let probed = catch_unwind(AssertUnwindSafe(|| DiskStream::probe_resampled(path, rate)))
        .ok()
        .flatten();
    // Absurde Dateiraten gelten auch für den Strom nicht (1 Hz würde 48000 fach aufgeblasen).
    if let Some((file_rate, _)) = probed
        && !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&file_rate)
    {
        return Err(rustdaw_io::LoadError::InvalidRate.to_string());
    }
    if let Some((_, frames)) = probed
        && frames > stream_above
    {
        return Ok(Loaded::Stream(StreamInfo {
            path: path.to_path_buf(),
            frames,
            rate,
        }));
    }
    // Der Kopf der Datei kann lügen (zu kleine Länge). Gilt die Datei danach als kurz, darf der
    // Dekoder nicht viel mehr liefern, als der Kopf sagt (eine Sekunde Spielraum für
    // ungenaue Längen), und nie mehr als die allgemeine Obergrenze.
    let max_frames = match probed {
        Some((_, frames)) => frames
            .saturating_add(u64::from(rate))
            .min(default_max_frames(rate)),
        None => default_max_frames(rate),
    };
    let loaded = catch_unwind(AssertUnwindSafe(|| {
        load_audio_limited(path, rate, max_frames)
    }))
    .map_err(|_| "Dekoder abgebrochen".to_string())?;
    let buffer = loaded.map_err(|e| e.to_string())?;
    // Einmal hier wandeln, nicht bei jedem Plan. `ClipAudio` gibt überschüssige Kapazität
    // zurück, der Puffer lebt lange und wird gezählt.
    Ok(Loaded::Memory(ClipAudio::new(buffer.left, buffer.right)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_io::{AudioBuffer, WavFormat, load_audio, write_wav};
    use std::path::PathBuf;

    const WAIT: Duration = Duration::from_secs(20);

    /// Eigener Ordner im Temp Ordner je Test, damit parallele Tests sich nicht stören.
    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("arpeo-cliploader-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Schreibt `frames` Frames Stereo als 32 Bit Float WAV: links eine Rampe, rechts deren
    /// Gegenteil.
    fn write_fixture(dir: &Path, name: &str, rate: u32, frames: usize) -> PathBuf {
        let left: Vec<f32> = (0..frames)
            .map(|i| (i as f32 / frames as f32) - 0.5)
            .collect();
        let right = left.iter().map(|v| -v).collect();
        let path = dir.join(name);
        let buffer = AudioBuffer {
            sample_rate: rate,
            left,
            right,
        };
        write_wav(&path, &buffer, WavFormat::Float32).unwrap();
        path
    }

    fn loader(rate: u32) -> ClipLoader {
        ClipLoader::new(rate, DEFAULT_WORKERS).unwrap()
    }

    #[test]
    fn loads_a_wav_into_a_ready_buffer() {
        let dir = temp_dir("ok");
        let path = write_fixture(&dir, "a.wav", 48_000, 4_800);
        let mut l = loader(48_000);
        assert!(l.request(AssetId(1), &path));
        assert!(matches!(l.state(AssetId(1)), Some(LoadState::Loading)));
        let events = l.wait_idle(WAIT);
        let bytes = 4_800 * 2 * 4;
        assert_eq!(
            events,
            vec![LoadEvent {
                asset: AssetId(1),
                outcome: LoadOutcome::Ready { bytes },
            }]
        );
        let buf = l.buffer(AssetId(1)).expect("bereit");
        assert_eq!(l.sample_rate(), 48_000);
        assert_eq!(buf.left().len(), 4_800);
        assert_eq!(buf.right().len(), 4_800);
        assert!((buf.left()[0] + 0.5).abs() < 1e-6);
        assert!((buf.right()[0] - 0.5).abs() < 1e-6);
        assert_eq!(l.bytes(AssetId(1)), Some(bytes));
        assert_eq!(l.total_bytes(), bytes);
        assert!(l.is_idle());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resamples_to_the_loader_rate() {
        let dir = temp_dir("rate");
        let path = write_fixture(&dir, "a.wav", 44_100, 44_100);
        let mut l = loader(48_000);
        l.request(AssetId(1), &path);
        l.wait_idle(WAIT);
        let buf = l.buffer(AssetId(1)).expect("bereit");
        assert!(
            (buf.len() as i64 - 48_000).abs() <= 4,
            "Länge {}",
            buf.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_and_corrupt_files_fail() {
        let dir = temp_dir("fail");
        let corrupt = dir.join("kaputt.wav");
        std::fs::write(&corrupt, b"das ist kein RIFF").unwrap();
        let mut l = loader(48_000);
        l.request(AssetId(1), dir.join("fehlt.wav"));
        l.request(AssetId(2), &corrupt);
        let events = l.wait_idle(WAIT);
        assert_eq!(events.len(), 2);
        for asset in [AssetId(1), AssetId(2)] {
            assert!(
                matches!(l.state(asset), Some(LoadState::Failed(reason)) if !reason.is_empty()),
                "{asset:?}: {:?}",
                l.state(asset)
            );
            assert!(l.buffer(asset).is_none());
            assert_eq!(l.bytes(asset), None);
        }
        assert!(
            events
                .iter()
                .all(|e| matches!(e.outcome, LoadOutcome::Failed(_)))
        );
        assert_eq!(l.total_bytes(), 0);
        // Gescheitert bleibt gescheitert, ohne erneuten Versuch bei gleichem Pfad.
        assert!(!l.request(AssetId(2), &corrupt));
        assert_eq!(l.loads_started(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn forged_flac_length_and_absurd_wav_fail_with_a_message() {
        let dir = temp_dir("forged");
        // FLAC mit gefälschter Länge im Kopf (1000 Frames), echt viel länger.
        let flac = Path::new(env!("CARGO_MANIFEST_DIR")).join("../io/tests/fixtures/s.flac");
        let mut bytes = std::fs::read(flac).unwrap();
        bytes[21] &= 0xF0;
        bytes[22..26].copy_from_slice(&1000u32.to_be_bytes());
        let forged = dir.join("falsch.flac");
        std::fs::write(&forged, &bytes).unwrap();
        // WAV mit 1 Hz.
        let slow = dir.join("langsam.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 1,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&slow, spec).unwrap();
        for _ in 0..20_000 {
            w.write_sample(0i16).unwrap();
        }
        w.finalize().unwrap();
        let mut l = loader(48_000);
        l.request(AssetId(1), &forged);
        l.request(AssetId(2), &slow);
        l.wait_idle(WAIT);
        for asset in [AssetId(1), AssetId(2)] {
            assert!(
                matches!(l.state(asset), Some(LoadState::Failed(r)) if !r.is_empty()),
                "{asset:?}: {:?}",
                l.state(asset)
            );
            assert!(l.buffer(asset).is_none());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_source_is_loaded_once() {
        let dir = temp_dir("dedupe");
        let path = write_fixture(&dir, "a.wav", 48_000, 480);
        let mut l = loader(48_000);
        assert!(l.request(AssetId(1), &path));
        assert!(!l.request(AssetId(1), &path));
        assert_eq!(l.loads_started(), 1);
        assert_eq!(l.pending(), 1);
        let events = l.wait_idle(WAIT);
        assert_eq!(events.len(), 1);
        assert!(!l.request(AssetId(1), &path));
        assert_eq!(l.loads_started(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_path_replaces_the_old_load() {
        let dir = temp_dir("path");
        let short = write_fixture(&dir, "kurz.wav", 48_000, 480);
        let long = write_fixture(&dir, "lang.wav", 48_000, 960);
        let mut l = loader(48_000);
        l.request(AssetId(1), &short);
        assert!(l.request(AssetId(1), &long));
        let events = l.wait_idle(WAIT);
        assert_eq!(events.len(), 1, "das Ergebnis des alten Pfads verfällt");
        assert_eq!(l.buffer(AssetId(1)).expect("bereit").len(), 960);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_rate_change_reloads_everything() {
        let dir = temp_dir("reload");
        let a = write_fixture(&dir, "a.wav", 48_000, 4_800);
        let b = write_fixture(&dir, "b.wav", 44_100, 4_410);
        let mut l = loader(48_000);
        l.request(AssetId(1), &a);
        l.request(AssetId(2), &b);
        l.wait_idle(WAIT);
        let before = l.generation();
        assert!(!l.set_sample_rate(48_000));
        assert!(!l.set_sample_rate(0));
        assert!(l.set_sample_rate(44_100));
        assert_eq!(l.sample_rate(), 44_100);
        assert!(l.generation() > before, "bereite Puffer sind weggefallen");
        assert!(matches!(l.state(AssetId(1)), Some(LoadState::Loading)));
        assert!(l.buffer(AssetId(2)).is_none());
        assert_eq!(l.loads_started(), 4);
        l.wait_idle(WAIT);
        for asset in [AssetId(1), AssetId(2)] {
            let buf = l.buffer(asset).expect("bereit");
            assert!((buf.len() as i64 - 4_410).abs() <= 4, "{asset:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn generation_counts_changes_of_ready_buffers() {
        let dir = temp_dir("generation");
        let a = write_fixture(&dir, "a.wav", 48_000, 480);
        let b = write_fixture(&dir, "b.wav", 48_000, 480);
        let mut l = loader(48_000);
        assert_eq!(l.generation(), 0);
        l.request(AssetId(1), &a);
        l.request(AssetId(2), &b);
        assert_eq!(l.generation(), 0, "wartende Einträge ändern den Plan nicht");
        l.wait_idle(WAIT);
        assert_eq!(l.generation(), 2);
        assert_eq!(l.poll(), vec![]);
        assert_eq!(l.generation(), 2);
        // Unbenutzte Quelle entfernen.
        l.retain(|asset| asset == AssetId(2));
        assert_eq!(l.generation(), 3);
        assert!(l.state(AssetId(1)).is_none());
        assert_eq!(l.total_bytes(), 480 * 2 * 4);
        // Nichts entfernt, nichts geändert.
        l.retain(|_| true);
        assert_eq!(l.generation(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Misst, wie lange das Laden langer Dateien dauert, getrennt nach Dekodieren mit Wandeln
    /// ([`load_audio`]) und dem ganzen Weg durch den Lader mit allen Dateien zugleich. Von Hand:
    ///
    /// ```text
    /// RUSTDAW_DECODE_BENCH=/pfad/a.mp3:/pfad/b.wav \
    ///     cargo test -p rustdaw-app --release decode_time -- --ignored --nocapture
    /// ```
    ///
    /// Ohne Variable misst er zwei erzeugte WAV Dateien von 5 Minuten, eine bei 44,1 kHz (wird
    /// auf 48 kHz gewandelt) und eine bei 48 kHz (ohne Wandeln).
    #[test]
    #[ignore = "Messung, von Hand starten"]
    fn decode_time_of_long_files() {
        let dir = temp_dir("bench");
        let paths: Vec<PathBuf> = match std::env::var("RUSTDAW_DECODE_BENCH") {
            Ok(list) if !list.is_empty() => list.split(':').map(PathBuf::from).collect(),
            _ => vec![
                write_fixture(&dir, "lang-44k1.wav", 44_100, 44_100 * 300),
                write_fixture(&dir, "lang-48k.wav", 48_000, 48_000 * 300),
            ],
        };
        for path in &paths {
            let started = Instant::now();
            let loaded = load_audio(path, 48_000).expect("lädt");
            let seconds = loaded.left.len() as f64 / 48_000.0;
            println!(
                "load_audio {}: {:.0} s Audio in {:.2} s",
                path.display(),
                seconds,
                started.elapsed().as_secs_f64()
            );
        }
        let mut l = loader(48_000);
        let started = Instant::now();
        for (index, path) in paths.iter().enumerate() {
            l.request(AssetId(index as u32 + 1), path);
        }
        l.wait_idle(Duration::from_secs(600));
        println!(
            "ClipLoader, {} Dateien mit {DEFAULT_WORKERS} Lader Threads: {:.2} s",
            paths.len(),
            started.elapsed().as_secs_f64()
        );
        assert!(l.is_idle());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn removed_entries_ignore_late_results() {
        let dir = temp_dir("late");
        let a = write_fixture(&dir, "a.wav", 48_000, 480);
        let mut l = loader(48_000);
        l.request(AssetId(1), &a);
        l.retain(|_| false);
        assert!(l.is_idle());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(l.poll(), vec![]);
        assert!(l.state(AssetId(1)).is_none());
        assert_eq!(l.generation(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Bytes eines Stereo Puffers mit `frames` Frames.
    fn size(frames: usize) -> usize {
        frames * 2 * 4
    }

    fn set(ids: &[u32]) -> HashSet<AssetId> {
        ids.iter().map(|i| AssetId(*i)).collect()
    }

    /// Lädt `frames` lange Dateien als Quellen 1, 2, ... und wartet.
    fn loaded_many(dir: &Path, frames: &[usize]) -> ClipLoader {
        let mut l = loader(48_000);
        for (i, f) in frames.iter().enumerate() {
            let path = write_fixture(dir, &format!("{i}.wav"), 48_000, *f);
            l.request(AssetId(i as u32 + 1), &path);
        }
        l.wait_idle(WAIT);
        l
    }

    #[test]
    fn the_default_budget_is_1024_mb() {
        let l = loader(48_000);
        assert_eq!(DEFAULT_BUDGET_MB, 1024);
        assert_eq!(l.budget_bytes(), 1024 * 1024 * 1024);
    }

    #[test]
    fn over_budget_the_least_recently_used_warm_buffer_goes_first() {
        let dir = temp_dir("budget-lru");
        let mut l = loaded_many(&dir, &[1_000, 1_000, 1_000]);
        assert_eq!(l.total_bytes(), size(3_000));
        // Nutzung in der Reihenfolge 3, 1, 2: 3 ist am längsten ungenutzt.
        for id in [3, 1, 2] {
            assert!(l.buffer(AssetId(id)).is_some());
        }
        l.release_unused(set(&[]));
        // Alle warm, alles im Budget: nichts geht.
        assert_eq!(l.evictions(), 0);
        assert_eq!(l.total_bytes(), size(3_000));
        l.set_budget_bytes(size(2_000));
        assert_eq!(l.evictions(), 1);
        assert!(l.state(AssetId(3)).is_none());
        assert!(l.state(AssetId(1)).is_some());
        assert!(l.state(AssetId(2)).is_some());
        l.set_budget_bytes(size(1_000));
        assert!(l.state(AssetId(1)).is_none(), "1 ist älter als 2");
        assert!(l.state(AssetId(2)).is_some());
        assert_eq!(l.total_bytes(), size(1_000));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn needed_buffers_are_never_released() {
        let dir = temp_dir("budget-needed");
        let mut l = loaded_many(&dir, &[1_000, 1_000, 1_000]);
        l.release_unused(set(&[2]));
        l.set_budget_bytes(0);
        assert!(l.state(AssetId(1)).is_none());
        assert!(l.state(AssetId(3)).is_none());
        assert!(matches!(l.state(AssetId(2)), Some(LoadState::Ready(_))));
        assert!(l.is_needed(AssetId(2)));
        assert_eq!(l.total_bytes(), size(1_000));
        assert_eq!(l.evictions(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_released_buffer_stays_valid_for_a_plan_that_holds_it_and_reloads_on_demand() {
        let dir = temp_dir("budget-reload");
        let mut l = loaded_many(&dir, &[1_000]);
        let held = l.buffer(AssetId(1)).unwrap();
        l.release_unused(set(&[]));
        l.set_budget_bytes(0);
        assert!(l.state(AssetId(1)).is_none());
        // Der Lader hat seinen Arc losgelassen, der Plan hält den einzigen.
        assert_eq!(Arc::strong_count(&held), 1);
        assert_eq!(held.len(), 1_000);
        // Wird die Quelle wieder gebraucht, lädt sie neu.
        l.set_budget_mb(DEFAULT_BUDGET_MB);
        let started = l.loads_started();
        l.release_unused(set(&[1]));
        assert!(l.request(AssetId(1), dir.join("0.wav")));
        assert_eq!(l.loads_started(), started + 1);
        l.wait_idle(WAIT);
        assert_eq!(l.buffer(AssetId(1)).unwrap().len(), 1_000);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_warm_buffer_needed_again_is_not_decoded_again_and_bumps_the_generation() {
        let dir = temp_dir("budget-warm");
        let mut l = loaded_many(&dir, &[1_000]);
        l.release_unused(set(&[]));
        let generation = l.generation();
        let started = l.loads_started();
        l.release_unused(set(&[1]));
        assert!(!l.request(AssetId(1), dir.join("0.wav")));
        assert_eq!(l.loads_started(), started);
        assert!(
            l.generation() > generation,
            "der Plan muss neu gebaut werden"
        );
        assert!(l.is_needed(AssetId(1)));
        assert!(l.buffer(AssetId(1)).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_load_pushes_warm_buffers_out_instead_of_streaming() {
        let dir = temp_dir("budget-room");
        let mut l = loader(48_000);
        l.set_budget_bytes(size(1_500));
        let a = write_fixture(&dir, "a.wav", 48_000, 1_000);
        let b = write_fixture(&dir, "b.wav", 48_000, 1_000);
        l.release_unused(set(&[1]));
        l.request(AssetId(1), &a);
        l.wait_idle(WAIT);
        // Quelle 1 ist warm, Quelle 2 neu und gebraucht.
        l.release_unused(set(&[2]));
        l.request(AssetId(2), &b);
        l.wait_idle(WAIT);
        assert!(matches!(l.state(AssetId(2)), Some(LoadState::Ready(_))));
        assert!(l.state(AssetId(1)).is_none());
        assert_eq!(l.evictions(), 1);
        assert_eq!(l.budget_streams(), 0);
        assert!(l.total_bytes() <= l.budget_bytes());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn needed_sources_over_budget_load_through_the_stream_path() {
        let dir = temp_dir("budget-stream");
        let mut l = loader(48_000);
        l.set_budget_bytes(size(1_500));
        // Zu groß für das Budget: streamt von Anfang an.
        let big = write_fixture(&dir, "big.wav", 48_000, 3_000);
        l.request(AssetId(1), &big);
        l.wait_idle(WAIT);
        assert!(matches!(l.state(AssetId(1)), Some(LoadState::Streamed(_))));
        assert!(l.source(AssetId(1)).is_some());
        assert_eq!(l.total_bytes(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn simultaneous_loads_cannot_overshoot_the_budget() {
        let dir = temp_dir("budget-overshoot");
        let mut l = loader(48_000);
        // Jede Datei passt allein, zwei zusammen nicht: alle Aufträge sehen leeres Budget.
        l.set_budget_bytes(size(1_500));
        for i in 0..4 {
            let path = write_fixture(&dir, &format!("{i}.wav"), 48_000, 1_000);
            l.request(AssetId(i + 1), &path);
        }
        l.wait_idle(WAIT);
        let ready = l
            .states()
            .filter(|(_, s)| matches!(s, LoadState::Ready(_)))
            .count();
        let streamed = l
            .states()
            .filter(|(_, s)| matches!(s, LoadState::Streamed(_)))
            .count();
        assert_eq!((ready, streamed), (1, 3));
        assert_eq!(l.budget_streams(), 3);
        assert!(l.total_bytes() <= l.budget_bytes());
        // Jede Quelle liefert dem Plan etwas.
        assert!((1..=4).all(|i| l.source(AssetId(i)).is_some()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unneeded_entries_without_a_buffer_are_dropped_at_once() {
        let dir = temp_dir("budget-unneeded");
        let mut l = loader(48_000);
        let missing = dir.join("fehlt.wav");
        l.request(AssetId(1), &missing);
        l.request(AssetId(2), write_fixture(&dir, "b.wav", 48_000, 100));
        l.wait_idle(WAIT);
        assert!(matches!(l.state(AssetId(1)), Some(LoadState::Failed(_))));
        l.release_unused(set(&[]));
        assert!(l.state(AssetId(1)).is_none());
        // Ein warmer Puffer in der alten Rate fällt beim Ratenwechsel weg, ohne neu zu laden.
        let started = l.loads_started();
        assert!(l.set_sample_rate(44_100));
        assert_eq!(l.loads_started(), started);
        assert!(l.state(AssetId(2)).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
