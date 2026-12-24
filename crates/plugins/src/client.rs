//! DAW Seite des Plugin Prozesses (ADR 0023, Stufe 2).
//!
//! [`spawn`] startet `rustdaw-plugin-host` für eine Plugin Instanz und liefert zwei Hälften:
//!
//! * [`PluginControl`] für alles außerhalb des Audio Threads: Parameter, Latenz, Ende. Blockiert
//!   bis zur Antwort des Hosts, höchstens [`HostConfig::reply_timeout`].
//! * [`PluginAudio`] für den Audio Thread: [`PluginAudio::process`] allokiert nicht, sperrt
//!   nicht und wartet nie länger als die übergebene Frist.
//!
//! **Trockenes Signal statt Stille.** Verpasst der Host die Frist, ist er noch mit einem
//! früheren Block beschäftigt, meldet das Plugin einen Fehler oder ist der Prozess tot, kopiert
//! `process` den Eingang unverändert in den Ausgang. Ein Effekt, der kurz ausfällt, lässt so die
//! Spur hörbar, statt ein Loch zu reißen. Bei Plugins mit Latenz verschiebt sich der trockene
//! Block gegen den nassen, das ist ein hörbarer Sprung, aber leiser als Stille. Verpasste
//! Fristen und Blöcke, die wegen eines noch laufenden Blocks ausfallen, zählt ein Atomic
//! ([`PluginAudio::misses`]).
//!
//! **Absturz.** Ein Wächter Thread wartet auf das Ende des Prozesses. Endet er, markiert der
//! Wächter die Instanz als tot und weckt einen wartenden Audio Thread sofort über den Futex,
//! der dann trocken weiterläuft. Danach beendet er die Prozessgruppe, damit keine Kinder des
//! Plugins übrig bleiben.
//!
//! **Prozess.** Der Host läuft in einer eigenen Prozessgruppe und bekommt vor dem `exec`
//! `PR_SET_PDEATHSIG`, stirbt also mit dem Thread, der [`spawn`] aufgerufen hat. Dieser Thread
//! muss deshalb so lange leben wie die Instanz (ein Linux Detail: das Signal hängt am Thread,
//! nicht am Prozess). Den geteilten Speicher und den Steuerkanal erbt der Host als Deskriptoren,
//! deren Nummern auf der Befehlszeile stehen.

use std::io::{BufReader, Read, Write};
use std::os::fd::{AsRawFd, BorrowedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group};
use rustix::thread::futex;

use crate::control::{
    Caps, MAX_PARAMS, MAX_PRESETS, MAX_STATE, ParamInfo, Reply, Request, Status, read_line,
};
use crate::plugin_host::CHANNELS;
use crate::scanner::bin_candidates;
use crate::shm::{
    CONTROL_PITCH, CONTROL_PRESSURE, MAX_FRAMES, NOTE_RING, PARAM_RING, PackedControl, PackedNote,
    RESULT_OK, SharedBlock, now_ns, pack_param,
};

/// Name des Host Programms.
pub const HOST_BIN: &str = "rustdaw-plugin-host";
/// Standard Frist für den Start, also Laden, Instanz anlegen und Aktivieren.
pub const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
/// Standard Frist für eine Antwort auf dem Steuerkanal.
pub const DEFAULT_REPLY_TIMEOUT: Duration = Duration::from_secs(2);
/// Kürzeste Frist für Anfragen, bei denen das Plugin viel tun darf: Zustand laden und sichern,
/// Fenster öffnen. Sampler laden dabei ganze Bibliotheken.
const SLOW_REPLY_TIMEOUT: Duration = Duration::from_secs(60);
/// So lange darf der Host nach `shutdown` brauchen, dann wird er beendet.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

/// Wie der Host gestartet wird.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCommand {
    /// Das Programm.
    pub program: PathBuf,
}

impl HostCommand {
    /// Ein bestimmtes Programm.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// Der Host zum laufenden Programm, gesucht wie der Scanner (`scanner::bin_candidates`),
    /// sonst nur der Name, dann sucht das System über `PATH`.
    pub fn locate() -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|exe| {
                bin_candidates(&exe, HOST_BIN)
                    .into_iter()
                    .find(|p| p.is_file())
            })
            .map_or_else(|| Self::new(HOST_BIN), Self::new)
    }
}

/// Was der Host laden soll und wie.
#[derive(Clone, Debug, PartialEq)]
pub struct HostConfig {
    /// Plugin Datei.
    pub plugin: PathBuf,
    /// ID des Plugins in der Datei.
    pub id: String,
    /// Abtastrate.
    pub sample_rate: f64,
    /// Größter Block in Frames, höchstens [`MAX_FRAMES`].
    pub max_frames: u32,
    /// Frist für den Start.
    pub startup_timeout: Duration,
    /// Frist für jede Antwort auf dem Steuerkanal.
    pub reply_timeout: Duration,
    /// Rechnet für einen Export statt für die Wiedergabe. Plugins dürfen dann langsamer und
    /// genauer rechnen.
    pub offline: bool,
}

impl HostConfig {
    /// Konfiguration mit den Standard Fristen.
    pub fn new(plugin: impl Into<PathBuf>, id: &str, sample_rate: f64, max_frames: u32) -> Self {
        Self {
            plugin: plugin.into(),
            id: id.to_owned(),
            sample_rate,
            max_frames,
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            reply_timeout: DEFAULT_REPLY_TIMEOUT,
            offline: false,
        }
    }
}

/// Fehler beim Start oder auf dem Steuerkanal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    /// Ungültige Konfiguration oder Anfrage, nichts wurde gestartet oder gesendet.
    Invalid(String),
    /// Geteilter Speicher, Socket oder Prozess ließen sich nicht anlegen.
    Spawn(String),
    /// Das Plugin passt nicht, etwa weil es kein Stereo Effekt ist.
    Unsupported(String),
    /// Der Host meldet einen Fehler, beim Start (Datei, ID, Aktivieren) oder auf eine Anfrage.
    Failed(String),
    /// Der Host Prozess ist beendet.
    Exited,
    /// Der Host hat innerhalb der Frist nicht geantwortet und wurde beendet.
    Timeout,
    /// Der Host hat etwas Unlesbares geschickt und wurde beendet.
    Protocol(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(e) => write!(f, "ungültig: {e}"),
            Self::Spawn(e) => write!(f, "Plugin Prozess nicht startbar: {e}"),
            Self::Unsupported(e) => write!(f, "Plugin nicht unterstützt: {e}"),
            Self::Failed(e) => write!(f, "Plugin Prozess meldet: {e}"),
            Self::Exited => write!(f, "Plugin Prozess beendet"),
            Self::Timeout => write!(f, "Plugin Prozess antwortet nicht"),
            Self::Protocol(e) => write!(f, "Plugin Prozess unlesbar: {e}"),
        }
    }
}

impl std::error::Error for HostError {}

/// Zustand, den beide Hälften und der Wächter teilen.
struct Shared {
    shm: SharedBlock,
    dead: AtomicBool,
    misses: AtomicU64,
    /// Zahl der bisher ausgegebenen [`PluginAudio`]. Nur die jüngste rechnet.
    generation: AtomicU32,
    /// Weitere Ausgänge des Plugins, siehe [`Caps::outputs`].
    outputs: AtomicU32,
}

impl Shared {
    /// Lässt alle Noten des Plugins los, spätestens mit dem nächsten Block.
    fn panic(&self) {
        let header = self.shm.header();
        let write = header.note_write.load(Ordering::Acquire);
        header.note_panic_at.store(write, Ordering::Relaxed);
        header.note_panic.fetch_add(1, Ordering::AcqRel);
    }

    fn mark_dead(&self) {
        self.dead.store(true, Ordering::Release);
        let _ = futex::wake(&self.shm.header().done, futex::Flags::empty(), u32::MAX);
    }
}

/// Startet den Host für `config` und wartet bis zur Meldung `ready`, höchstens
/// [`HostConfig::startup_timeout`]. Blockiert, gehört also nicht in den Audio Thread.
pub fn spawn(
    command: &HostCommand,
    config: &HostConfig,
) -> Result<(PluginControl, PluginAudio), HostError> {
    if !(config.sample_rate.is_finite() && config.sample_rate >= 1000.0) {
        return Err(HostError::Invalid(format!(
            "Abtastrate {}",
            config.sample_rate
        )));
    }
    if config.max_frames == 0 || config.max_frames > MAX_FRAMES {
        return Err(HostError::Invalid(format!(
            "Blockgröße {} außerhalb 1 bis {MAX_FRAMES}",
            config.max_frames
        )));
    }
    let (shm, shm_fd) =
        SharedBlock::create(CHANNELS, config.max_frames).map_err(HostError::Spawn)?;
    let (ours, theirs) = UnixStream::pair().map_err(|e| HostError::Spawn(e.to_string()))?;
    let (shm_raw, control_raw) = (shm_fd.as_raw_fd(), theirs.as_raw_fd());
    let mut cmd = Command::new(&command.program);
    cmd.arg("--plugin")
        .arg(&config.plugin)
        .arg("--id")
        .arg(&config.id)
        .arg("--sample-rate")
        .arg(config.sample_rate.to_string())
        .arg("--shm-fd")
        .arg(shm_raw.to_string())
        .arg("--control-fd")
        .arg(control_raw.to_string())
        .args(
            config
                .offline
                .then_some(["--offline", "1"])
                .iter()
                .flatten(),
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .process_group(0);
    // SAFETY: Die Funktion läuft im Kind zwischen `fork` und `exec`. Sie ruft nur rustix
    // Systemaufrufe ohne Allokation und ohne Sperren auf (`fcntl`, `prctl`), die nach `fork`
    // erlaubt sind. Die beiden Nummern sind im Kind dieselben offenen Deskriptoren wie hier,
    // weil `shm_fd` und `theirs` bis nach `spawn` leben.
    unsafe {
        cmd.pre_exec(move || {
            for fd in [shm_raw, control_raw] {
                // `CLOEXEC` nur im Kind aufheben, damit gleichzeitig gestartete andere Kinder
                // der DAW die Deskriptoren nicht erben.
                rustix::io::fcntl_setfd(BorrowedFd::borrow_raw(fd), rustix::io::FdFlags::empty())?;
            }
            rustix::process::set_parent_process_death_signal(Some(Signal::KILL))?;
            Ok(())
        });
    }
    let child = cmd
        .spawn()
        .map_err(|e| HostError::Spawn(format!("{}: {e}", command.program.display())))?;
    drop(theirs);
    drop(shm_fd);
    // Mit `process_group(0)` ist die Gruppe die PID des Hosts.
    let group = Pid::from_child(&child);
    let shared = Arc::new(Shared {
        shm,
        dead: AtomicBool::new(false),
        misses: AtomicU64::new(0),
        generation: AtomicU32::new(0),
        outputs: AtomicU32::new(0),
    });
    let (exit_tx, exit_rx) = mpsc::channel();
    let watcher = {
        let shared = shared.clone();
        let mut child = child;
        std::thread::Builder::new()
            .name("plugin-watch".into())
            .spawn(move || {
                let status = child.wait().ok();
                // Kinder des Plugins mit beenden. Eine leere Gruppe meldet nur einen Fehler.
                let _ = kill_process_group(group, Signal::KILL);
                shared.mark_dead();
                let _ = exit_tx.send(status);
            })
            .map_err(|e| HostError::Spawn(e.to_string()))?
    };
    let writer = ours
        .try_clone()
        .map_err(|e| HostError::Spawn(e.to_string()))?;
    let mut control = PluginControl {
        shared: shared.clone(),
        reader: BufReader::new(ours),
        writer,
        group,
        watcher: Some(watcher),
        exit: exit_rx,
        exit_status: None,
        latency: 0,
        caps: Caps::default(),
        reply_timeout: config.reply_timeout,
    };
    control.set_timeout(config.startup_timeout)?;
    match control.read_reply()? {
        Reply::Ready {
            channels,
            latency,
            caps,
        } if channels == CHANNELS => (control.latency, control.caps) = (latency, caps),
        Reply::Ready { channels, .. } => {
            return Err(control.fail(HostError::Protocol(format!("{channels} Kanäle"))));
        }
        Reply::Unsupported(text) => return Err(HostError::Unsupported(text)),
        Reply::Error(text) => return Err(HostError::Failed(text)),
        other => return Err(control.fail(HostError::Protocol(format!("{other:?}")))),
    }
    let outputs = u32::from(control.caps.outputs);
    shared.outputs.store(outputs, Ordering::Relaxed);
    control.set_timeout(config.reply_timeout)?;
    let audio = control.audio();
    Ok((control, audio))
}

/// Hälfte für alles außerhalb des Audio Threads. Beendet den Host beim Drop.
pub struct PluginControl {
    shared: Arc<Shared>,
    reader: BufReader<UnixStream>,
    writer: UnixStream,
    group: Pid,
    watcher: Option<JoinHandle<()>>,
    exit: mpsc::Receiver<Option<ExitStatus>>,
    exit_status: Option<Option<ExitStatus>>,
    latency: u32,
    caps: Caps,
    reply_timeout: Duration,
}

impl PluginControl {
    /// Eine neue Hälfte für den Audio Thread. Die vorige rechnet ab jetzt nicht mehr und lässt
    /// das Signal trocken ([`DryReason::Superseded`]). So wandert ein Plugin auf einen anderen
    /// Platz oder überlebt den Neustart der Engine, ohne neu zu laden. Klingende Noten enden.
    pub fn audio(&self) -> PluginAudio {
        PluginAudio::of(&self.shared)
    }

    /// Was das Plugin kann.
    pub fn caps(&self) -> Caps {
        self.caps
    }

    /// Kennung des Audio Threads im Host (`gettid`), damit die DAW ihm Echtzeit Priorität geben
    /// kann. `None`, solange er nicht läuft. Der Wert kommt aus dem fremden Prozess, deshalb nur
    /// zusammen mit [`PluginControl::pid`] verwenden.
    pub fn audio_thread(&self) -> Option<u32> {
        let tid = self.shared.shm.header().host_tid.load(Ordering::Acquire);
        (tid != 0).then_some(tid)
    }

    /// Laufender Stand: Latenz, Fenster, geänderter Zustand. Setzt `changed` im Host zurück.
    pub fn status(&mut self) -> Result<Status, HostError> {
        match self.request(&Request::Status)? {
            Reply::Status(status) => {
                self.latency = status.latency;
                Ok(status)
            }
            other => Err(self.unexpected(other)),
        }
    }

    /// Sichert den Zustand des Plugins (`clap.state`). Das Format gehört dem Plugin.
    pub fn save_state(&mut self) -> Result<Vec<u8>, HostError> {
        self.slow(|this| match this.request(&Request::SaveState)? {
            Reply::State(len) => {
                let mut data = vec![0u8; len];
                match this.reader.read_exact(&mut data) {
                    Ok(()) => Ok(data),
                    Err(_) => Err(this.fail(HostError::Timeout)),
                }
            }
            Reply::Error(text) => Err(HostError::Failed(text)),
            other => Err(this.unexpected(other)),
        })
    }

    /// Lädt einen Zustand aus [`PluginControl::save_state`].
    pub fn load_state(&mut self, data: &[u8]) -> Result<(), HostError> {
        if data.len() > MAX_STATE {
            return Err(HostError::Invalid(format!("{} Bytes Zustand", data.len())));
        }
        if self.is_dead() {
            return Err(HostError::Exited);
        }
        self.slow(|this| {
            this.send(&Request::LoadState(data.len()))?;
            let written = this.writer.write_all(data);
            written.map_err(|e| this.write_failed(&e))?;
            let reply = this.read_reply()?;
            this.done(reply)
        })
    }

    /// Öffnet das eigene Fenster des Plugins oder holt es wieder hervor.
    pub fn open_gui(&mut self, title: &str) -> Result<(), HostError> {
        let title = title.chars().take(200).collect();
        self.slow(|this| {
            let reply = this.request(&Request::OpenGui(title))?;
            this.done(reply)
        })
    }

    /// Schließt das Fenster. Ist keines offen, passiert nichts.
    pub fn close_gui(&mut self) -> Result<(), HostError> {
        self.slow(|this| {
            let reply = this.request(&Request::CloseGui)?;
            this.done(reply)
        })
    }

    fn done(&self, reply: Reply) -> Result<(), HostError> {
        match reply {
            Reply::Ok => Ok(()),
            Reply::Error(text) => Err(HostError::Failed(text)),
            other => Err(self.unexpected(other)),
        }
    }

    /// Führt `f` mit der längeren Frist aus.
    fn slow<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, HostError>,
    ) -> Result<T, HostError> {
        self.set_timeout(self.reply_timeout.max(SLOW_REPLY_TIMEOUT))?;
        let result = f(self);
        self.set_timeout(self.reply_timeout)?;
        result
    }

    /// Prozess ID des Hosts, zugleich seine Prozessgruppe.
    pub fn pid(&self) -> u32 {
        self.group.as_raw_nonzero().get() as u32
    }

    /// Ob der Host Prozess beendet ist.
    pub fn is_dead(&self) -> bool {
        self.shared.dead.load(Ordering::Acquire)
    }

    /// Verpasste Blöcke bisher, siehe [`PluginAudio::misses`].
    pub fn misses(&self) -> u64 {
        self.shared.misses.load(Ordering::Relaxed)
    }

    /// Latenz in Frames, wie sie der Host beim Start gemeldet hat.
    pub fn startup_latency(&self) -> u32 {
        self.latency
    }

    /// Fragt die Latenz neu ab.
    pub fn latency(&mut self) -> Result<u32, HostError> {
        match self.request(&Request::Latency)? {
            Reply::Latency(n) => {
                self.latency = n;
                Ok(n)
            }
            other => Err(self.unexpected(other)),
        }
    }

    /// Die Parameter des Plugins, höchstens [`MAX_PARAMS`].
    pub fn params(&mut self) -> Result<Vec<ParamInfo>, HostError> {
        let mut first = Some(self.request(&Request::Params)?);
        let mut out = Vec::new();
        loop {
            let reply = match first.take() {
                Some(reply) => reply,
                None => self.read_reply()?,
            };
            match reply {
                Reply::Param(info) if out.len() < MAX_PARAMS => out.push(info),
                Reply::End => return Ok(out),
                other => return Err(self.unexpected(other)),
            }
        }
    }

    /// Die Namen der Presets, die das Plugin mitbringt, höchstens [`MAX_PRESETS`].
    pub fn presets(&mut self) -> Result<Vec<String>, HostError> {
        self.slow(|this| {
            let mut reply = this.request(&Request::Presets)?;
            let mut out = Vec::new();
            loop {
                match reply {
                    Reply::Preset(name) if out.len() < MAX_PRESETS => out.push(name),
                    Reply::End => return Ok(out),
                    other => return Err(this.unexpected(other)),
                }
                reply = this.read_reply()?;
            }
        })
    }

    /// Lädt das Preset an der Stelle `index` aus [`PluginControl::presets`].
    pub fn load_preset(&mut self, index: usize) -> Result<(), HostError> {
        self.slow(|this| {
            let reply = this.request(&Request::LoadPreset(index))?;
            this.done(reply)
        })
    }

    /// Setzt einen Parameter, wirksam ab dem nächsten Block.
    pub fn set_param(&mut self, id: u32, value: f64) -> Result<(), HostError> {
        if !value.is_finite() {
            return Err(HostError::Invalid(format!("Wert {value}")));
        }
        let reply = self.request(&Request::Set { id, value })?;
        self.done(reply)
    }

    /// Schaltet den Sidechain Eingang und alle weiteren Ausgänge ein oder aus. Ein VST3 Plugin
    /// startet dafür kurz neu, seine Latenz kann danach eine andere sein.
    pub fn connect(&mut self, side: bool, outputs: bool) -> Result<(), HostError> {
        self.slow(|s| {
            let reply = s.request(&Request::Connect { side, outputs })?;
            s.done(reply)
        })
    }

    /// Beendet den Host sauber und wartet auf sein Ende, nach `SHUTDOWN_GRACE` mit
    /// `SIGKILL`. Liefert den Exit Status, wenn er sich lesen ließ.
    pub fn shutdown(mut self) -> Option<ExitStatus> {
        self.stop()
    }

    fn stop(&mut self) -> Option<ExitStatus> {
        if let Some(status) = self.exit_status {
            return status;
        }
        if !self.is_dead() {
            let _ = self.send(&Request::Shutdown);
        }
        let status = match self.exit.recv_timeout(SHUTDOWN_GRACE) {
            Ok(status) => status,
            Err(_) => {
                self.kill();
                self.exit.recv().ok().flatten()
            }
        };
        if let Some(watcher) = self.watcher.take() {
            let _ = watcher.join();
        }
        self.exit_status = Some(status);
        status
    }

    fn kill(&self) {
        if !self.is_dead() {
            let _ = kill_process_group(self.group, Signal::KILL);
        }
    }

    fn set_timeout(&mut self, timeout: Duration) -> Result<(), HostError> {
        let timeout = Some(timeout.max(Duration::from_millis(1)));
        let socket = self.reader.get_ref();
        socket
            .set_read_timeout(timeout)
            .and_then(|()| socket.set_write_timeout(timeout))
            .map_err(|e| HostError::Spawn(e.to_string()))
    }

    fn send(&mut self, request: &Request) -> Result<(), HostError> {
        let mut line = request.encode();
        line.push('\n');
        let written = self.writer.write_all(line.as_bytes());
        written.map_err(|e| self.write_failed(&e))
    }

    /// Nimmt der Host nichts mehr an, hängt er: beenden wie bei einer fehlenden Antwort.
    fn write_failed(&self, e: &std::io::Error) -> HostError {
        match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => {
                self.fail(HostError::Timeout)
            }
            _ => HostError::Exited,
        }
    }

    fn request(&mut self, request: &Request) -> Result<Reply, HostError> {
        if self.is_dead() {
            return Err(HostError::Exited);
        }
        self.send(request)?;
        self.read_reply()
    }

    /// Liest eine Antwort. Eine Frist oder Unlesbares beendet den Host, weil der Kanal danach
    /// nicht mehr im Takt ist.
    fn read_reply(&mut self) -> Result<Reply, HostError> {
        match read_line(&mut self.reader) {
            Ok(Some(line)) => match Reply::parse(&line) {
                Some(reply) => Ok(reply),
                None => Err(self.fail(HostError::Protocol(line))),
            },
            Ok(None) => Err(HostError::Exited),
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                Err(self.fail(HostError::Timeout))
            }
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                Err(self.fail(HostError::Protocol(e.to_string())))
            }
            Err(_) => Err(HostError::Exited),
        }
    }

    fn unexpected(&self, reply: Reply) -> HostError {
        self.fail(HostError::Protocol(format!("unerwartet {reply:?}")))
    }

    fn fail(&self, error: HostError) -> HostError {
        self.kill();
        error
    }
}

impl Drop for PluginControl {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Warum ein Block trocken blieb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DryReason {
    /// Der Host Prozess ist beendet.
    Dead,
    /// Der Host hat die Frist verpasst.
    DeadlineMissed,
    /// Der Host war noch mit einem früheren, verspäteten Block beschäftigt.
    Busy,
    /// Das Plugin meldete einen Fehler für diesen Block.
    PluginError,
    /// Eine jüngere Hälfte hat übernommen, siehe [`PluginControl::audio`].
    Superseded,
    /// Puffer leer, ungleich lang oder größer als `max_frames`.
    BadBlock,
}

/// Ergebnis von [`PluginAudio::process`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processed {
    /// Der Ausgang kommt vom Plugin.
    Wet,
    /// Der Ausgang ist der Eingang.
    Dry(DryReason),
}

/// Zeiten eines verarbeiteten Blocks, gemessen mit der monotonen Uhr beider Prozesse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockTiming {
    /// Vom Wecken durch die DAW bis der Host wach war.
    pub wake: Duration,
    /// Vom Wecken bis die DAW das Ergebnis hatte.
    pub round_trip: Duration,
}

/// Eine Note für das Plugin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    /// Frame im nächsten Block, ab dem sie gilt.
    pub offset: u32,
    /// MIDI Tonhöhe, 0 bis 127.
    pub key: u8,
    /// Anschlag 0 bis 1.
    pub velocity: f32,
    /// Beginn, sonst Ende.
    pub on: bool,
}

/// Ein Regler der Tastatur für das Plugin: Rad, Pedal oder Druck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    /// Frame im nächsten Block, ab dem er gilt.
    pub offset: u32,
    /// MIDI Controller 0 bis 127, [`Control::PRESSURE`] oder [`Control::PITCH`].
    pub number: u8,
    /// 0 bis 127, beim Pitch Rad 0 bis 16383 mit 8192 in der Mitte.
    pub value: u16,
}

impl Control {
    /// Das Modulationsrad.
    pub const MODULATION: u8 = 1;
    /// Druck auf die ganze Tastatur.
    pub const PRESSURE: u8 = CONTROL_PRESSURE;
    /// Das Pitch Rad.
    pub const PITCH: u8 = CONTROL_PITCH;
}

/// Stand des Transports am Anfang eines Blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    /// Ob die Wiedergabe läuft.
    pub playing: bool,
    /// Tempo in Schlägen je Minute, 0 wenn unbekannt.
    pub tempo: f64,
    /// Position in Schlägen (Viertel).
    pub beats: f64,
    /// Position in Sekunden.
    pub seconds: f64,
}

/// Hälfte für den Audio Thread.
///
/// Gibt den geteilten Speicher frei, wenn sie als letzte fällt. Das ist ein `munmap` und gehört
/// deshalb nicht in den Audio Thread: die Engine reicht die Hälfte zum Abbauen zurück.
pub struct PluginAudio {
    shared: Arc<Shared>,
    generation: u32,
    max_frames: usize,
    timing: Option<BlockTiming>,
    late: Late,
    /// Frames des letzten Blocks, wenn ihn das Plugin gerechnet hat, sonst 0.
    wet: usize,
}

/// Der jüngste Wert je Regler, für den im Ring kein Platz war. Ohne ihn bliebe ein Rad verstellt,
/// wenn das Plugin lange keinen Block bekam, etwa im Bypass.
struct Late {
    values: [Option<u16>; CONTROLS],
    any: bool,
}

/// So viele Regler gibt es, siehe [`Control::number`].
const CONTROLS: usize = CONTROL_PITCH as usize + 1;

impl PluginAudio {
    fn of(shared: &Arc<Shared>) -> Self {
        let generation = shared.generation.fetch_add(1, Ordering::AcqRel) + 1;
        shared.panic();
        Self {
            generation,
            max_frames: shared.shm.layout().max_frames as usize,
            shared: shared.clone(),
            timing: None,
            late: Late {
                values: [None; CONTROLS],
                any: false,
            },
            wet: 0,
        }
    }

    /// Größter Block in Frames.
    pub fn max_frames(&self) -> usize {
        self.max_frames
    }

    /// Ob der Host Prozess beendet ist.
    pub fn is_dead(&self) -> bool {
        self.shared.dead.load(Ordering::Acquire)
    }

    /// Blöcke, die wegen verpasster Frist oder eines noch laufenden Blocks trocken blieben.
    pub fn misses(&self) -> u64 {
        self.shared.misses.load(Ordering::Relaxed)
    }

    /// Zeiten des letzten nassen Blocks, `None` wenn der Host unplausible Zeiten schrieb.
    pub fn last_timing(&self) -> Option<BlockTiming> {
        self.timing
    }

    /// Legt eine Note für den nächsten Block bereit. Echtzeit sicher. Die Noten eines Blocks
    /// kommen in der Reihenfolge ihrer `offset`. Fällt der Block aus, holt der Host sie mit dem
    /// nächsten nach. Ist kein Platz mehr, lässt das Plugin alle Noten los, damit keine hängt.
    pub fn note(&mut self, note: Note) {
        let packed = PackedNote {
            offset: note.offset,
            key: note.key,
            velocity: note.velocity,
            on: note.on,
        };
        self.catch_up();
        if self.is_current() && !self.push(packed.pack()) {
            self.shared.panic();
        }
    }

    /// Legt einen Regler der Tastatur bereit, in einer Reihe mit den Noten. Echtzeit sicher. Ist
    /// kein Platz mehr, folgt der letzte Wert, sobald das Plugin wieder Blöcke bekommt.
    pub fn control(&mut self, control: Control) {
        let packed = PackedControl {
            offset: control.offset,
            number: control.number,
            value: control.value,
        };
        self.catch_up();
        if !self.is_current() || (!self.late.any && self.push(packed.pack())) {
            return;
        }
        if let Some(late) = self.late.values.get_mut(usize::from(control.number)) {
            *late = Some(control.value);
            self.late.any = true;
        }
    }

    /// Reicht nach, was in [`Late`] wartet, soweit Platz ist.
    fn catch_up(&mut self) {
        if !self.late.any || !self.is_current() {
            return;
        }
        for number in 0..CONTROLS as u8 {
            let Some(value) = self.late.values[usize::from(number)] else {
                continue;
            };
            let control = PackedControl {
                offset: 0,
                number,
                value,
            };
            if !self.push(control.pack()) {
                return;
            }
            self.late.values[usize::from(number)] = None;
        }
        self.late.any = false;
    }

    /// Schreibt in den Ring. `false`, wenn er voll ist.
    fn push(&mut self, word: u64) -> bool {
        let shm = &self.shared.shm;
        let header = shm.header();
        let write = header.note_write.load(Ordering::Relaxed);
        let read = header.note_read.load(Ordering::Acquire);
        if write.wrapping_sub(read) >= NOTE_RING as u32 {
            return false;
        }
        shm.note(write).store(word, Ordering::Relaxed);
        header
            .note_write
            .store(write.wrapping_add(1), Ordering::Release);
        true
    }

    /// Lässt alle Noten los. Echtzeit sicher.
    pub fn all_notes_off(&mut self) {
        if self.is_current() {
            self.shared.panic();
        }
    }

    /// Setzt den Parameter `id` ab dem nächsten Block, `value` normalisiert von 0 bis 1 über
    /// seinen Bereich. Echtzeit sicher. `false`, wenn der Ring voll ist oder diese Hälfte nicht
    /// mehr gilt.
    pub fn automate(&mut self, id: u32, value: f32) -> bool {
        if !self.is_current() {
            return false;
        }
        let shm = &self.shared.shm;
        let header = shm.header();
        let write = header.param_write.load(Ordering::Relaxed);
        let read = header.param_read.load(Ordering::Acquire);
        if write.wrapping_sub(read) >= PARAM_RING as u32 {
            return false;
        }
        shm.param(write)
            .store(pack_param(id, value), Ordering::Relaxed);
        header
            .param_write
            .store(write.wrapping_add(1), Ordering::Release);
        true
    }

    /// Setzt den Transport für den nächsten Block. Echtzeit sicher.
    pub fn set_transport(&mut self, transport: Transport) {
        if !self.is_current() {
            return;
        }
        let header = self.shared.shm.header();
        header
            .playing
            .store(u32::from(transport.playing), Ordering::Relaxed);
        for (word, value) in [
            (&header.tempo, transport.tempo),
            (&header.beats, transport.beats),
            (&header.seconds, transport.seconds),
        ] {
            word.store(value.to_bits(), Ordering::Relaxed);
        }
    }

    fn is_current(&self) -> bool {
        self.shared.generation.load(Ordering::Acquire) == self.generation
    }

    /// Verarbeitet einen Stereo Block mit dem Plugin und wartet höchstens `timeout`.
    ///
    /// Echtzeit sicher: keine Allokation, keine Sperre, kein Warten über `timeout` hinaus. Die
    /// Systemaufrufe sind ein `futex` Wecken und ein `futex` Warten mit Frist. Alle Puffer
    /// müssen gleich lang sein, höchstens [`PluginAudio::max_frames`]. Bei jedem Ausfall wird
    /// der Eingang in den Ausgang kopiert (siehe Modul Doku). Werte aus dem Plugin, die nicht
    /// endlich sind, werden 0.
    pub fn process(
        &mut self,
        input: [&[f32]; 2],
        output: [&mut [f32]; 2],
        timeout: Duration,
    ) -> Processed {
        self.process_keyed(input, None, output, timeout)
    }

    /// Wie [`PluginAudio::process`], dazu das Signal für den Sidechain, so lang wie der Eingang.
    /// Ohne ist er still.
    pub fn process_keyed(
        &mut self,
        input: [&[f32]; 2],
        key: Option<[&[f32]; 2]>,
        output: [&mut [f32]; 2],
        timeout: Duration,
    ) -> Processed {
        self.wet = 0;
        let frames = input[0].len();
        let fits = frames > 0
            && frames <= self.max_frames
            && input[1].len() == frames
            && output.iter().all(|o| o.len() == frames)
            && key.is_none_or(|k| k.iter().all(|k| k.len() == frames));
        if !fits {
            return dry(input, output, DryReason::BadBlock);
        }
        if self.is_dead() {
            return dry(input, output, DryReason::Dead);
        }
        if !self.is_current() {
            return dry(input, output, DryReason::Superseded);
        }
        self.catch_up();
        let shm = &self.shared.shm;
        let header = shm.header();
        // Die Nummer steht im Kopf statt in der Hälfte: beim Tausch kann die alte noch einen Block
        // anfordern, nachdem es die neue schon gibt.
        let last = header.request.load(Ordering::Acquire);
        if header.done.load(Ordering::Acquire) != last {
            self.shared.misses.fetch_add(1, Ordering::Relaxed);
            return dry(input, output, DryReason::Busy);
        }
        let write = |to: &[AtomicU32], samples: &[f32]| {
            for (dst, src) in to.iter().zip(samples) {
                dst.store(src.to_bits(), Ordering::Relaxed);
            }
        };
        for (ch, samples) in (0..).zip(input) {
            write(shm.input(ch), samples);
        }
        for (ch, samples) in (0..).zip(key.into_iter().flatten()) {
            write(shm.side(ch), samples);
        }
        header
            .side
            .store(u32::from(key.is_some()), Ordering::Relaxed);
        header.frames.store(frames as u32, Ordering::Relaxed);
        let start = now_ns();
        header.request_ns.store(start, Ordering::Relaxed);
        let seq = last.wrapping_add(1);
        header.request.store(seq, Ordering::Release);
        let _ = futex::wake(&header.request, futex::Flags::empty(), 1);

        let timeout_ns = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        let deadline = start.saturating_add(timeout_ns);
        loop {
            let done = header.done.load(Ordering::Acquire);
            if done == seq {
                break;
            }
            if self.is_dead() {
                return dry(input, output, DryReason::Dead);
            }
            let now = now_ns();
            if now >= deadline {
                self.shared.misses.fetch_add(1, Ordering::Relaxed);
                return dry(input, output, DryReason::DeadlineMissed);
            }
            let left = deadline - now;
            let wait = futex::Timespec {
                tv_sec: (left / 1_000_000_000) as i64,
                tv_nsec: (left % 1_000_000_000) as i64,
            };
            // Kehrt zurück bei `done != done_alt`, Wecken, Signal oder Fristende. Alles wird
            // oben neu geprüft.
            let _ = futex::wait(&header.done, futex::Flags::empty(), done, Some(&wait));
        }
        let end = now_ns();
        if header.result.load(Ordering::Relaxed) != RESULT_OK {
            return dry(input, output, DryReason::PluginError);
        }
        for (ch, out) in (0..).zip(output) {
            read(shm.output(ch), out);
        }
        self.wet = frames;
        let woke = header.woke_ns.load(Ordering::Relaxed);
        self.timing = (start <= woke && woke <= end).then(|| BlockTiming {
            wake: Duration::from_nanos(woke - start),
            round_trip: Duration::from_nanos(end - start),
        });
        Processed::Wet
    }

    /// Liest den weiteren Ausgang `output` (ab 0) des letzten Blocks. Echtzeit sicher. `false`,
    /// wenn der Block ausfiel, eine andere Länge hatte oder es den Ausgang nicht gibt, `left` und
    /// `right` bleiben dann, wie sie sind.
    pub fn extra(&self, output: usize, left: &mut [f32], right: &mut [f32]) -> bool {
        let fits = self.wet > 0 && left.len() == self.wet && right.len() == self.wet;
        if !fits
            || output >= self.shared.outputs.load(Ordering::Relaxed) as usize
            || !self.is_current()
        {
            return false;
        }
        for (ch, out) in [(0, left), (1, right)] {
            read(self.shared.shm.extra(output as u32, ch), out);
        }
        true
    }
}

/// Kopiert Samples aus dem geteilten Speicher. Was nicht endlich ist, wird 0.
fn read(from: &[AtomicU32], to: &mut [f32]) {
    for (dst, src) in to.iter_mut().zip(from) {
        let v = f32::from_bits(src.load(Ordering::Relaxed));
        *dst = if v.is_finite() { v } else { 0.0 };
    }
}

fn dry(input: [&[f32]; 2], output: [&mut [f32]; 2], reason: DryReason) -> Processed {
    for (src, dst) in input.into_iter().zip(output) {
        let n = src.len().min(dst.len());
        dst[..n].copy_from_slice(&src[..n]);
        dst[n..].fill(0.0);
    }
    Processed::Dry(reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_configs_start_nothing() {
        let cmd = HostCommand::new("/gibt/es/nicht");
        for config in [
            HostConfig::new("/p/x.clap", "x", f64::NAN, 128),
            HostConfig::new("/p/x.clap", "x", 48_000.0, 0),
            HostConfig::new("/p/x.clap", "x", 48_000.0, MAX_FRAMES + 1),
        ] {
            assert!(matches!(spawn(&cmd, &config), Err(HostError::Invalid(_))));
        }
    }

    #[test]
    fn a_missing_host_program_is_a_spawn_error() {
        let cmd = HostCommand::new("/gibt/es/nicht/rustdaw-plugin-host");
        let got = spawn(&cmd, &HostConfig::new("/p/x.clap", "x", 48_000.0, 128));
        assert!(matches!(got, Err(HostError::Spawn(_))), "{:?}", got.err());
    }

    /// Der Tausch der Hälften mitten in einem Block: die alte fordert ihn an, nachdem die neue
    /// schon da ist.
    #[test]
    fn a_new_half_follows_a_block_the_old_one_requested_late() {
        let (shm, _fd) = SharedBlock::create(CHANNELS, 64).unwrap();
        let shared = Arc::new(Shared {
            shm,
            dead: AtomicBool::new(false),
            misses: AtomicU64::new(0),
            generation: AtomicU32::new(0),
            outputs: AtomicU32::new(0),
        });
        let mut new = PluginAudio::of(&shared);
        let header = shared.shm.header();
        header.request.store(1, Ordering::Release);
        header.done.store(1, Ordering::Release);
        let host = {
            let shared = shared.clone();
            std::thread::spawn(move || {
                let header = shared.shm.header();
                let until = std::time::Instant::now() + Duration::from_secs(5);
                while header.request.load(Ordering::Acquire) != 2 {
                    if std::time::Instant::now() > until {
                        return;
                    }
                    std::thread::yield_now();
                }
                header.result.store(RESULT_OK, Ordering::Relaxed);
                header.done.store(2, Ordering::Release);
                let _ = futex::wake(&header.done, futex::Flags::empty(), 1);
            })
        };
        let silent = [0.0f32; 64];
        let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
        let got = new.process([&silent, &silent], [&mut l, &mut r], Duration::from_secs(5));
        host.join().unwrap();
        assert_eq!(got, Processed::Wet);
    }

    #[test]
    fn dry_copies_and_pads_with_silence() {
        let (l, r) = ([1.0, 2.0], [3.0, 4.0]);
        let (mut ol, mut or) = ([9.0; 2], [9.0; 3]);
        let got = dry([&l, &r], [&mut ol, &mut or], DryReason::Dead);
        assert_eq!(got, Processed::Dry(DryReason::Dead));
        assert_eq!((ol, or), ([1.0, 2.0], [3.0, 4.0, 0.0]));
    }
}
