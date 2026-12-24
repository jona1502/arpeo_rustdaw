//! Kind Seite des Plugin Prozesses (ADR 0023): lädt genau eine Plugin Instanz, verarbeitet Blöcke
//! aus dem geteilten Speicher und betreibt das Fenster des Plugins.
//!
//! Nur für das Programm `rustdaw-plugin-host` gedacht. Das Laden führt fremden Code aus, der
//! abstürzen oder hängen kann, deshalb läuft das nie im Prozess der DAW.
//!
//! **Haupt Thread.** Er besitzt die Instanz und läuft in einer `poll` Schleife über den
//! Steuerkanal ([`crate::control`]), den Wecker der Rückrufe ([`crate::host_callbacks`]), das
//! Fenster ([`crate::x11`]) und die Zeitgeber und Deskriptoren des Plugins. JUCE, DPF und andere
//! Baukästen treiben ihre Oberfläche nur über diese an.
//!
//! **Audio Thread.** Er wartet auf dem Futex `request` im geteilten Speicher ([`crate::shm`]),
//! verarbeitet einen Block und meldet ihn über `done`. Noten kommen über den Ring im geteilten
//! Speicher, Parameter vom Steuerkanal über einen kleinen Briefkasten, beide als Ereignisse in
//! den nächsten Block. Kommt kein Block, gehen Parameter nach kurzer Zeit über `params.flush`.
//!
//! **Anschlüsse.** Der Haupt Ausgang muss Mono oder Stereo haben, sonst zählen seine ersten zwei
//! Kanäle. Mono wird auf beide Seiten verteilt, ein Mono Eingang bekommt die Mitte. Weitere
//! Eingänge (Sidechain) bleiben still, weitere Ausgänge verfallen. Instrumente brauchen keinen
//! Eingang.
//!
//! **Neustart.** Verlangt das Plugin `request_restart` (etwa für eine neue Latenz), hält der Haupt
//! Thread den Audio Thread an, aktiviert die Instanz neu und startet ihn wieder. Blöcke der DAW
//! aus dieser Zeit verpassen ihre Frist und bleiben trocken.

mod clap;
pub(crate) mod lv2;
mod vst3;

use std::io::{BufReader, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use clack_extensions::gui::GuiSize;
use clack_extensions::posix_fd::FdFlags;
use rustix::event::{PollFd, PollFlags};
use rustix::io::FdFlags as DescriptorFlags;
use rustix::process::{Resource, Rlimit, setrlimit};
use rustix::thread::futex;

use crate::control::{
    Caps, MAX_PARAMS, MAX_PRESET_NAME, MAX_PRESETS, MAX_STATE, ParamInfo, Reply, Request, Status,
    read_line,
};
use crate::host_callbacks::{Signals, Watches};
use crate::info::PluginFormat;
use crate::shm::{
    EXTRA_OUTPUTS, NOTE_RING, PARAM_RING, PackedControl, PackedEvent, PackedNote, RESULT_BAD_BLOCK,
    RESULT_OK, RESULT_PLUGIN_ERROR, SharedBlock, now_ns, unpack_param,
};
use crate::x11::{HostWindow, WindowEvent};

/// Kanäle je Richtung zwischen DAW und Host.
pub const CHANNELS: u32 = 2;
/// So viele Anschlüsse je Richtung und Kanäle je Anschluss werden bedient.
const MAX_PORTS: u32 = 64;
pub(crate) const MAX_PORT_CHANNELS: u32 = 64;
/// Höchstens so viele Parameter Änderungen gehen in einen Block, der Rest in den nächsten.
const EVENTS_PER_BLOCK: usize = 64;
/// So lange schläft der Audio Thread höchstens am Stück, bevor er nach dem Ende fragt.
const IDLE_WAIT_NS: i64 = 50_000_000;
/// So lange wartet das Sichern höchstens, bis gesetzte Parameter beim Plugin sind.
const SETTLE: Duration = Duration::from_millis(500);
/// So viel Rechenzeit am Stück darf ein Thread mit Echtzeit Priorität verbrauchen, bevor der
/// Kernel den Prozess beendet. rtkit verlangt diese Grenze, 200 ms ist seine eigene.
const RT_LIMIT_US: u64 = 200_000;
/// Frist für die Bytes eines Zustands, der gerade geschickt wird.
const STATE_READ_TIMEOUT: Duration = Duration::from_secs(10);
/// Größe eines Fensters, dessen Plugin keine nennt.
const DEFAULT_GUI: GuiSize = GuiSize {
    width: 800,
    height: 600,
};

/// Aufruf des Host Programms.
#[derive(Clone, Debug, PartialEq)]
pub struct HostArgs {
    /// Plugin Datei.
    pub plugin: PathBuf,
    /// ID des Plugins in der Datei.
    pub id: String,
    /// Abtastrate.
    pub sample_rate: f64,
    /// Deskriptor des geteilten Speichers, geerbt von der DAW.
    pub shm_fd: RawFd,
    /// Deskriptor des Steuerkanals (Unix Socket), geerbt von der DAW.
    pub control_fd: RawFd,
    /// Rechnet für einen Export, nicht für die Wiedergabe.
    pub offline: bool,
}

/// Liest `--plugin <datei> --id <id> --sample-rate <hz> --shm-fd <n> --control-fd <n>`,
/// dazu `--offline 1` für einen Export.
pub fn parse_args(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<HostArgs> {
    let (mut plugin, mut id, mut rate, mut shm, mut control) = (None, None, None, None, None);
    let mut offline = false;
    while let Some(key) = args.next() {
        let value = args.next()?;
        match key.to_str()? {
            "--plugin" => plugin = Some(PathBuf::from(value)),
            "--id" => id = Some(value.into_string().ok()?),
            "--sample-rate" => {
                rate = Some(value.to_str()?.parse::<f64>().ok()?).filter(|r| r.is_finite())
            }
            "--shm-fd" => shm = Some(value.to_str()?.parse::<RawFd>().ok()?),
            "--control-fd" => control = Some(value.to_str()?.parse::<RawFd>().ok()?),
            "--offline" => offline = value == "1",
            _ => return None,
        }
    }
    let sample_rate = rate.filter(|&r| (1000.0..=1_000_000.0).contains(&r))?;
    Some(HostArgs {
        plugin: plugin?,
        id: id?,
        sample_rate,
        shm_fd: shm.filter(|&fd| fd > 2)?,
        control_fd: control.filter(|&fd| fd > 2)?,
        offline,
    })
}

/// Übernimmt einen geerbten Deskriptor und setzt `CLOEXEC`, damit Kinder des Plugins ihn nicht
/// erben und den Kanal offen halten.
///
/// # Safety
///
/// `fd` darf in diesem Prozess noch keinem anderen Besitzer gehören.
unsafe fn adopt(fd: RawFd) -> Option<OwnedFd> {
    // SAFETY: Nur ein Lesen der Flags, um zu prüfen, ob `fd` überhaupt offen ist. Der geliehene
    // Deskriptor lebt nur für diesen Aufruf.
    let open = rustix::io::fcntl_getfd(unsafe { BorrowedFd::borrow_raw(fd) }).is_ok();
    if !open {
        return None;
    }
    // SAFETY: `fd` ist offen und gehört nach dem Vertrag des Aufrufers niemandem sonst.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    rustix::io::fcntl_setfd(&owned, DescriptorFlags::CLOEXEC).ok()?;
    Some(owned)
}

/// Parameter Änderungen vom Steuerkanal an den Audio Thread. Der Audio Thread nimmt sie nur mit
/// `try_lock`, wartet also nie, schlimmstenfalls kommt eine Änderung einen Block später.
pub(crate) type Mailbox = Mutex<Vec<(u32, f64)>>;

/// Läuft den Host bis zum Ende. Antwortet beim Start mit `ready`, `unsupported` oder `error`.
///
/// Exit Codes: 0 nach `shutdown` oder geschlossenem Kanal, 2 wenn der Start scheitert, 64 bei
/// unbrauchbaren Deskriptoren.
///
/// # Safety
///
/// Lädt fremden Code (`clap_entry.init`, die Plugin Fabrik und die Instanz), der gegen die CLAP
/// Regeln verstoßen, abstürzen, hängen oder Speicher des Prozesses beliebig verändern kann.
/// Aufrufen nur im eigenen Host Prozess, nie im Prozess der DAW. Die Deskriptoren in `args`
/// dürfen keinem anderen Besitzer gehören.
pub unsafe fn run(args: HostArgs) -> ExitCode {
    // SAFETY: Nach dem Vertrag von `run` gehören die geerbten Deskriptoren niemandem sonst.
    let (Some(shm_fd), Some(control_fd)) = (unsafe { adopt(args.shm_fd) }, unsafe {
        adopt(args.control_fd)
    }) else {
        eprintln!("geerbte Deskriptoren fehlen");
        return ExitCode::from(64);
    };
    let control = UnixStream::from(control_fd);
    let Ok(mut writer) = control.try_clone() else {
        return ExitCode::from(64);
    };
    let mut send = move |reply: &Reply| -> bool {
        let mut line = reply.encode();
        line.push('\n');
        writer.write_all(line.as_bytes()).is_ok()
    };

    let shm = match SharedBlock::open(shm_fd.as_fd()) {
        Ok(shm) if shm.layout().channels == CHANNELS => Arc::new(shm),
        Ok(_) => {
            send(&Reply::Error("geteilter Speicher ist nicht Stereo".into()));
            return ExitCode::from(2);
        }
        Err(e) => {
            send(&Reply::Error(e));
            return ExitCode::from(2);
        }
    };
    drop(shm_fd);

    // Ohne diese Grenze lehnt rtkit Echtzeit Priorität für den Audio Thread ab. Sie begrenzt
    // zugleich ein Plugin, das mit Echtzeit Priorität in einer Endlosschleife hängt.
    let limit = Rlimit {
        current: Some(RT_LIMIT_US),
        maximum: Some(RT_LIMIT_US),
    };
    let _ = setrlimit(Resource::Rttime, limit);

    let max_frames = shm.layout().max_frames;
    // SAFETY: Vertrag von `run`: eigener Host Prozess.
    let started = unsafe {
        match PluginFormat::of(&args.plugin) {
            PluginFormat::Clap => clap::start(&args, max_frames),
            PluginFormat::Lv2 => lv2::start(&args, max_frames),
            PluginFormat::Vst3 => vst3::start(&args, max_frames),
        }
    };
    let mut plugin: Box<dyn Instance> = match started {
        Ok(plugin) => plugin,
        Err(reply) => {
            send(&reply);
            return ExitCode::from(2);
        }
    };
    let link = Link {
        shm,
        mailbox: Arc::new(Mutex::new(Vec::with_capacity(1024))),
    };
    if let Err(e) = plugin.start_audio(&link) {
        send(&Reply::Error(e));
        return ExitCode::from(2);
    }
    let latency = plugin.latency();
    let caps = plugin.caps();
    if !send(&Reply::Ready {
        channels: CHANNELS,
        latency,
        caps,
    }) {
        // Die DAW ist weg. Ohne Aufräumen enden, der Audio Thread hält noch den Prozessor.
        std::process::exit(0);
    }

    let mut reader = BufReader::new(control);
    let clean = main_loop(plugin.as_mut(), &mut reader, &mut send, &link);
    plugin.close_gui();
    plugin.stop_audio(&link);
    if clean {
        send(&Reply::Bye);
    }
    // Instanz und Eintrag werden nicht freigegeben: der Prozess endet ohnehin, und ein Plugin,
    // das erst beim Zerstören abstürzt, soll das saubere Ende nicht verderben.
    std::process::exit(0)
}

/// Die Schleife des Haupt Threads. `true` nach `shutdown`, `false` wenn der Kanal zu ist.
fn main_loop(
    plugin: &mut dyn Instance,
    reader: &mut BufReader<UnixStream>,
    send: &mut impl FnMut(&Reply) -> bool,
    link: &Link,
) -> bool {
    loop {
        // Was der letzte Durchlauf im Puffer ließ, meldet `poll` nicht mehr.
        let buffered = !reader.buffer().is_empty()
            || plugin
                .core()
                .window
                .as_ref()
                .is_some_and(HostWindow::has_buffered);
        let ready = wait(plugin.core(), reader.get_ref(), buffered);
        plugin.core().signals.drain();
        plugin.serve(link);
        serve_window(plugin, ready.window);
        plugin.serve_watches(&ready.fds);
        if !(ready.control || !reader.buffer().is_empty()) {
            continue;
        }
        let line = match read_line(reader) {
            Ok(Some(line)) => line,
            _ => return false,
        };
        let ok = match Request::parse(&line) {
            Some(Request::Shutdown) => return true,
            Some(request) => answer(plugin, request, reader, send, link),
            None => send(&Reply::Error(format!("unbekannte Anfrage {line:?}"))),
        };
        if !ok {
            return false;
        }
    }
}

/// Was `poll` gemeldet hat.
#[derive(Default)]
struct Ready {
    control: bool,
    window: bool,
    fds: Vec<(RawFd, FdFlags)>,
}

/// Wartet, bis es etwas zu tun gibt, höchstens bis zum nächsten Zeitgeber des Plugins.
fn wait(plugin: &Core, control: &UnixStream, buffered: bool) -> Ready {
    let timeout = if buffered {
        Some(Duration::ZERO)
    } else {
        plugin.watches.until_next(Instant::now())
    };
    let timeout = timeout.map(|t| rustix::event::Timespec {
        tv_sec: t.as_secs() as i64,
        tv_nsec: i64::from(t.subsec_nanos()),
    });
    let watched = plugin.watches.fds();
    let mut polls = vec![
        PollFd::from_borrowed_fd(control.as_fd(), PollFlags::IN),
        PollFd::from_borrowed_fd(plugin.signals.wake_fd(), PollFlags::IN),
    ];
    if let Some(window) = &plugin.window {
        polls.push(PollFd::from_borrowed_fd(window.as_fd(), PollFlags::IN));
    }
    let own = polls.len();
    for &(fd, flags) in &watched {
        let mut events = PollFlags::empty();
        events.set(PollFlags::IN, flags.contains(FdFlags::READ));
        events.set(PollFlags::OUT, flags.contains(FdFlags::WRITE));
        // SAFETY: Das Plugin hat den Deskriptor angemeldet und muss ihn abmelden, bevor es ihn
        // schließt. Tut es das nicht, meldet `poll` nur `NVAL`, gelesen wird hier nichts. Die
        // Nummer ist nicht negativ (geprüft in `register_fd`).
        let fd = unsafe { BorrowedFd::borrow_raw(fd) };
        polls.push(PollFd::from_borrowed_fd(fd, events));
    }
    if rustix::event::poll(&mut polls, timeout.as_ref()).is_err() {
        return Ready::default(); // Signal, der nächste Durchlauf wartet weiter
    }
    let mut ready = Ready {
        control: !polls[0].revents().is_empty(),
        window: own > 2 && !polls[2].revents().is_empty(),
        fds: Vec::new(),
    };
    for (&(fd, _), poll) in watched.iter().zip(&polls[own..]) {
        let got = poll.revents();
        if got.contains(PollFlags::NVAL) {
            plugin.watches.forget_fd(fd);
            continue;
        }
        let mut flags = FdFlags::empty();
        flags.set(FdFlags::READ, got.contains(PollFlags::IN));
        flags.set(FdFlags::WRITE, got.contains(PollFlags::OUT));
        flags.set(
            FdFlags::ERROR,
            got.intersects(PollFlags::ERR | PollFlags::HUP),
        );
        if !flags.is_empty() {
            ready.fds.push((fd, flags));
        }
    }
    ready
}

/// Legt einen Parameter in den Briefkasten. Nur der letzte Wert je Parameter zählt, so bleibt die
/// Schlange kurz.
pub(crate) fn set(mailbox: &Mailbox, id: u32, value: f64) {
    let mut queue = mailbox.lock().unwrap_or_else(|e| e.into_inner());
    match queue.iter_mut().find(|(i, _)| *i == id) {
        Some(entry) => entry.1 = value,
        None => queue.push((id, value)),
    }
}

/// Beantwortet eine Anfrage. `false`, wenn der Kanal nicht mehr geht.
fn answer(
    plugin: &mut dyn Instance,
    request: Request,
    reader: &mut BufReader<UnixStream>,
    send: &mut impl FnMut(&Reply) -> bool,
    link: &Link,
) -> bool {
    let mailbox = &*link.mailbox;
    let result = |r: Result<(), String>| r.map_or_else(Reply::Error, |()| Reply::Ok);
    match request {
        Request::Params => {
            plugin.params().into_iter().all(|p| send(&Reply::Param(p))) && send(&Reply::End)
        }
        Request::Set { id, value } => {
            if !plugin.core().param_ids.contains(&id) {
                return send(&Reply::Error(format!("unbekannter Parameter {id}")));
            }
            set(mailbox, id, value);
            send(&Reply::Ok)
        }
        Request::Latency => send(&Reply::Latency(plugin.latency())),
        Request::Status => {
            let status = Status {
                latency: plugin.latency(),
                gui_open: plugin.gui_open(),
                changed: plugin.core().signals.changed.swap(false, Ordering::AcqRel),
            };
            send(&Reply::Status(status))
        }
        Request::SaveState => {
            settle_params(plugin.core(), mailbox);
            match plugin.save_state() {
                Ok(data) => {
                    send(&Reply::State(data.len())) && reader.get_mut().write_all(&data).is_ok()
                }
                Err(e) => send(&Reply::Error(e)),
            }
        }
        Request::LoadState(len) => {
            let mut data = vec![0u8; len];
            let _ = reader.get_ref().set_read_timeout(Some(STATE_READ_TIMEOUT));
            let read = reader.read_exact(&mut data);
            let _ = reader.get_ref().set_read_timeout(None);
            read.is_ok() && send(&result(plugin.load_state(&data)))
        }
        Request::OpenGui(title) => {
            crate::x11_errors::survive();
            send(&result(plugin.open_gui(&title)))
        }
        Request::CloseGui => {
            plugin.close_gui();
            send(&Reply::Ok)
        }
        Request::Presets => {
            let names = plugin.presets();
            let short = |name: String| name.chars().take(MAX_PRESET_NAME).collect();
            let mut names = names.into_iter().take(MAX_PRESETS);
            names.all(|name| send(&Reply::Preset(short(name)))) && send(&Reply::End)
        }
        Request::LoadPreset(index) => {
            settle_params(plugin.core(), mailbox);
            let loaded = plugin.load_preset(index);
            if loaded.is_ok() {
                plugin.core().signals.changed.store(true, Ordering::Release);
            }
            send(&result(loaded))
        }
        Request::Connect { side, outputs } => {
            // Ein Neustart verlöre Werte, die noch unterwegs sind.
            settle_params(plugin.core(), mailbox);
            send(&result(plugin.connect(side, outputs, link)))
        }
        Request::Shutdown => true,
    }
}

/// Was Haupt Thread und Audio Thread mit der DAW verbindet.
struct Link {
    shm: Arc<SharedBlock>,
    mailbox: Arc<Mailbox>,
}

/// Was jede Instanz im Haupt Thread hat, gleich welches Format.
struct Core {
    signals: Arc<Signals>,
    watches: Rc<Watches>,
    window: Option<HostWindow>,
    param_ids: Vec<u32>,
}

impl Core {
    fn new(signals: Arc<Signals>, watches: Rc<Watches>) -> Self {
        Self {
            signals,
            watches,
            window: None,
            param_ids: Vec::new(),
        }
    }
}

/// Eine geladene, aktivierte Instanz im Haupt Thread. Je Format gibt es eine Umsetzung.
trait Instance {
    fn core(&self) -> &Core;
    fn core_mut(&mut self) -> &mut Core;
    fn caps(&mut self) -> Caps;
    fn latency(&mut self) -> u32;
    fn params(&mut self) -> Vec<ParamInfo>;
    fn save_state(&mut self) -> Result<Vec<u8>, String>;
    fn load_state(&mut self, data: &[u8]) -> Result<(), String>;

    /// Die Namen der Presets, die das Plugin mitbringt.
    fn presets(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// Lädt das Preset an dieser Stelle von [`Instance::presets`].
    fn load_preset(&mut self, _index: usize) -> Result<(), String> {
        Err("Plugin hat keine Presets".into())
    }

    /// Schaltet Sidechain und weitere Ausgänge ein oder aus. Nur VST3 kennt das, sonst sind sie
    /// immer an.
    fn connect(&mut self, _side: bool, _outputs: bool, _link: &Link) -> Result<(), String> {
        Ok(())
    }

    /// Startet den Audio Thread.
    fn start_audio(&mut self, link: &Link) -> Result<(), String>;

    /// Hält den Audio Thread an und deaktiviert die Instanz.
    fn stop_audio(&mut self, link: &Link);

    /// Bedient, was das Plugin über [`Signals`] verlangt hat, außer Wünschen an das Fenster.
    fn serve(&mut self, link: &Link);

    /// Zeitgeber und Deskriptoren des Plugins.
    fn serve_watches(&mut self, ready: &[(RawFd, FdFlags)]);

    /// Öffnet die Oberfläche. Ist sie schon offen, kommt das Fenster nach vorn.
    fn open_gui(&mut self, title: &str) -> Result<(), String>;

    /// Schließt die Oberfläche. Das Plugin gibt sie frei, bevor das Fenster verschwindet.
    fn close_gui(&mut self);

    fn gui_open(&self) -> bool;

    /// Ob der Nutzer das Fenster ziehen darf.
    fn resizable(&self) -> bool;

    /// Der Nutzer hat das Fenster gezogen.
    fn resized(&mut self, size: GuiSize);
}

/// Ein Plugin im Audio Thread. Ereignisse sammeln sich über [`Processor::param`],
/// [`Processor::note`] und [`Processor::panic`], bis ein Block oder [`Processor::flush`] sie
/// übergibt. Nach [`Processor::begin`] darf nichts davon Speicher holen, soweit es am Host liegt.
trait Processor: Send + 'static {
    /// Beginnt die Verarbeitung, im Audio Thread. `false`, wenn das Plugin ablehnt.
    fn begin(&mut self) -> bool;

    /// Beendet sie, im Audio Thread.
    fn end(&mut self);

    /// Der Anfang eines Blocks, vor allen Ereignissen.
    fn prepare(&mut self, _frames: usize, _at: &Position) {}

    /// Ein Parameter in der Einheit des Plugins, ab dem Anfang des Blocks.
    fn param(&mut self, id: u32, value: f64);

    /// Eine Note auf dem Frame `time` des Blocks. Die Zeiten fallen nie.
    fn note(&mut self, note: PackedNote, time: u32);

    /// Ein Regler der Tastatur ab dem Frame `time`, in einer Reihe mit den Noten.
    fn control(&mut self, control: PackedControl, time: u32);

    /// Alle Noten loslassen.
    fn panic(&mut self);

    /// Rechnet einen Block. Die Puffer haben mindestens `frames` Frames.
    fn process(
        &mut self,
        inputs: &mut PortBuffers,
        outputs: &mut PortBuffers,
        frames: usize,
        at: &Position,
    ) -> Outcome;

    /// Übergibt Parameter ohne Block. `asked`, wenn das Plugin es verlangt hat. Ob das Plugin
    /// dabei eigene Änderungen meldet.
    fn flush(&mut self, asked: bool) -> bool;
}

/// Was ein Block ergab.
struct Outcome {
    /// Der Ausgang gilt.
    ok: bool,
    /// Das Plugin hat selbst Parameter geändert.
    changed: bool,
}

/// Stand der Wiedergabe am Anfang des Blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Position {
    /// Schläge je Minute, 0 ohne Tempo.
    tempo: f64,
    beats: f64,
    seconds: f64,
    playing: bool,
}

impl Position {
    /// Aus dem Kopf des geteilten Speichers.
    fn read(shm: &SharedBlock) -> Self {
        let header = shm.header();
        let get = |w: &AtomicU64| {
            let v = f64::from_bits(w.load(Ordering::Relaxed));
            if v.is_finite() { v } else { 0.0 }
        };
        Self {
            tempo: get(&header.tempo),
            beats: get(&header.beats),
            seconds: get(&header.seconds),
            playing: header.playing.load(Ordering::Relaxed) != 0,
        }
    }
}

/// Der Audio Thread und sein Ende.
struct AudioThread<P> {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<P>,
}

impl<P> AudioThread<P> {
    /// Hält ihn an und gibt den Prozessor zurück.
    fn stop(self, shm: &SharedBlock) -> Option<P> {
        self.stop.store(true, Ordering::Release);
        let _ = futex::wake(&shm.header().request, futex::Flags::empty(), 1);
        self.handle.join().ok()
    }
}

/// Startet den Audio Thread mit einem Prozessor.
fn spawn_audio<P: Processor>(
    link: &Link,
    core: &Core,
    ports: Ports,
    ranges: Vec<Range>,
    processor: P,
) -> Result<AudioThread<P>, String> {
    let stop = Arc::new(AtomicBool::new(false));
    let audio = AudioLoop {
        shm: link.shm.clone(),
        mailbox: link.mailbox.clone(),
        stop: stop.clone(),
        signals: core.signals.clone(),
        ports,
        ranges,
    };
    let handle = std::thread::Builder::new()
        .name("plugin-audio".into())
        .spawn(move || {
            let caught =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| audio.run(processor)));
            // Ein Absturz des Audio Threads darf keinen Prozess hinterlassen, der nie mehr
            // antwortet. Die DAW sieht das Ende als Absturz und läuft trocken weiter.
            caught.unwrap_or_else(|_| std::process::abort())
        })
        .map_err(|e| format!("Audio Thread nicht startbar: {e}"))?;
    Ok(AudioThread { stop, handle })
}

/// Beendet den Prozess, wenn sich das Plugin nach einem verlangten Neustart nicht aktivieren
/// lässt. Die DAW sieht das als Absturz.
fn exit_unless_restarted(restarted: Result<(), String>) {
    if let Err(e) = restarted {
        eprintln!("Plugin nach Neustart nicht aktivierbar: {e}");
        std::process::exit(3);
    }
}

/// Ereignisse des Fensters und Wünsche des Plugins an es: schließen oder die Größe ändern.
fn serve_window(plugin: &mut dyn Instance, readable: bool) {
    if plugin
        .core()
        .signals
        .gui_closed
        .swap(false, Ordering::AcqRel)
    {
        plugin.close_gui();
    }
    let resizable = plugin.resizable();
    if let Some(size) = plugin.core().signals.take_gui_size()
        && let Some(window) = &mut plugin.core_mut().window
        && window.resize((size.width, size.height), resizable).is_err()
    {
        plugin.close_gui();
    }
    let Some(window) = &mut plugin.core_mut().window else {
        return;
    };
    if !(readable || window.has_buffered()) {
        return;
    }
    let events = window
        .pump(readable)
        .unwrap_or_else(|_| vec![WindowEvent::Close]);
    for event in events {
        match event {
            WindowEvent::Close => return plugin.close_gui(),
            WindowEvent::Resized(width, height) if resizable => {
                plugin.resized(GuiSize { width, height });
            }
            WindowEvent::Resized(..) => {}
        }
    }
}

/// Die Bereiche für die Automation. Sie dürfen sich nur ändern, solange das Plugin nicht aktiv
/// ist, der Audio Thread liest sie deshalb einmal beim Start.
fn ranges(params: &[ParamInfo]) -> Vec<Range> {
    let mut out: Vec<Range> = params
        .iter()
        .filter(|p| p.automatable)
        .map(|p| Range {
            id: p.id,
            min: p.min,
            max: p.max,
            stepped: p.stepped,
        })
        .collect();
    out.sort_by_key(|r| r.id);
    out
}

/// Ein Anschluss des Plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Port {
    channels: usize,
    main: bool,
}

/// Die Anschlüsse beider Richtungen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ports {
    inputs: Vec<Port>,
    outputs: Vec<Port>,
}

impl Ports {
    /// Der Eingang für den Sidechain: der erste neben dem Haupt Eingang.
    fn side(&self) -> Option<usize> {
        self.inputs.iter().position(|p| !p.main && p.channels > 0)
    }

    /// Die Ausgänge neben dem Haupt Ausgang, soweit sie bedient werden.
    fn extra(&self) -> impl Iterator<Item = usize> + use<'_> {
        let outputs = self.outputs.iter().enumerate();
        outputs
            .filter(|(_, p)| !p.main && p.channels > 0)
            .map(|(i, _)| i)
            .take(EXTRA_OUTPUTS as usize)
    }
}

/// Puffer mit der Grenze [`MAX_STATE`].
struct Capped(Vec<u8>);

impl Write for Capped {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.0.len() + buf.len() > MAX_STATE {
            return Err(std::io::Error::other("Zustand zu groß"));
        }
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Wartet, bis der Audio Thread alle gesetzten Parameter übergeben hat, sonst fehlten sie im
/// gesicherten Zustand. Begrenzt, falls er hängt.
fn settle_params(plugin: &Core, mailbox: &Mailbox) {
    let end = Instant::now() + SETTLE;
    loop {
        let empty = mailbox.lock().unwrap_or_else(|e| e.into_inner()).is_empty();
        if (empty && !plugin.signals.applying.load(Ordering::Acquire)) || Instant::now() >= end {
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Bereich eines Parameters, der sich automatisieren lässt.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    id: u32,
    min: f64,
    max: f64,
    stepped: bool,
}

impl Range {
    /// Der Wert zum normalisierten Wert von 0 bis 1.
    fn value(self, part: f32) -> f64 {
        let value = self.min + f64::from(part) * (self.max - self.min);
        let value = if self.stepped { value.round() } else { value };
        value.max(self.min).min(self.max)
    }
}

/// Alles, was der Audio Thread braucht.
struct AudioLoop {
    shm: Arc<SharedBlock>,
    mailbox: Arc<Mailbox>,
    stop: Arc<AtomicBool>,
    signals: Arc<Signals>,
    ports: Ports,
    /// Nach Kennung sortiert.
    ranges: Vec<Range>,
}

/// Puffer je Anschluss und Kanal.
type PortBuffers = Vec<Vec<Vec<f32>>>;

fn buffers(ports: &[Port], frames: usize) -> PortBuffers {
    ports
        .iter()
        .map(|p| vec![vec![0.0f32; frames]; p.channels])
        .collect()
}

impl AudioLoop {
    /// Wartet auf Blöcke, verarbeitet sie und meldet sie fertig. Holt nur vor der Schleife
    /// Speicher, abgesehen von einem Plugin, das mehr Ereignisse meldet als vorgesehen.
    fn run<P: Processor>(self, mut processor: P) -> P {
        crate::host_callbacks::mark_audio_thread();
        let header = self.shm.header();
        let tid = rustix::thread::gettid().as_raw_nonzero().get() as u32;
        header.host_tid.store(tid, Ordering::Release);
        let max = self.shm.layout().max_frames as usize;
        let mut inputs = buffers(&self.ports.inputs, max);
        let mut outputs = buffers(&self.ports.outputs, max);
        let idle = futex::Timespec {
            tv_sec: 0,
            tv_nsec: IDLE_WAIT_NS,
        };
        // Nicht der aktuelle Stand: ein Loslassen von vor dem Start dieses Threads gilt auch hier.
        let mut panic = 0;

        if !processor.begin() {
            eprintln!("Plugin startet die Verarbeitung nicht");
            std::process::exit(3);
        }
        // Nicht `request` lesen: die DAW darf den ersten Block schon nach `ready` anfordern, bevor
        // dieser Thread hier ankommt. `done` schreibt nur der Host, das ist der letzte fertige
        // Block.
        let mut seen = header.done.load(Ordering::Acquire);
        while !self.stop.load(Ordering::Acquire) {
            let request = header.request.load(Ordering::Acquire);
            if request == seen {
                let waited = futex::wait(&header.request, futex::Flags::empty(), seen, Some(&idle));
                if waited == Err(rustix::io::Errno::TIMEDOUT) {
                    self.take_values(&mut processor);
                    let asked = self.signals.flush.swap(false, Ordering::AcqRel);
                    let changed = processor.flush(asked);
                    self.passed_on(changed);
                }
                continue;
            }
            header.woke_ns.store(now_ns(), Ordering::Relaxed);
            let frames = header.frames.load(Ordering::Relaxed) as usize;
            let result = if frames == 0 || frames > max {
                RESULT_BAD_BLOCK
            } else {
                self.read_input(&mut inputs, frames);
                let at = Position::read(&self.shm);
                processor.prepare(frames, &at);
                self.take_values(&mut processor);
                self.take_notes(&mut processor, &mut panic, frames as u32);
                let outcome = processor.process(&mut inputs, &mut outputs, frames, &at);
                self.passed_on(outcome.changed);
                if outcome.ok {
                    self.write_output(&outputs, frames);
                    RESULT_OK
                } else {
                    RESULT_PLUGIN_ERROR
                }
            };
            header.result.store(result, Ordering::Relaxed);
            header.done.store(request, Ordering::Release);
            let _ = futex::wake(&header.done, futex::Flags::empty(), 1);
            seen = request;
        }
        processor.end();
        processor
    }

    /// Die Parameter sind beim Plugin. `changed`, wenn es selbst welche geändert hat.
    fn passed_on(&self, changed: bool) {
        self.signals.applying.store(false, Ordering::Release);
        if changed {
            self.signals.changed.store(true, Ordering::Release);
        }
    }

    /// Kopiert den Eingang in den Haupt Anschluss und den Sidechain in seinen, alle anderen bleiben
    /// still.
    fn read_input(&self, inputs: &mut PortBuffers, frames: usize) {
        let side = self.ports.side();
        let keyed = self.shm.header().side.load(Ordering::Relaxed) != 0;
        for (i, (port, info)) in inputs.iter_mut().zip(&self.ports.inputs).enumerate() {
            let (l, r) = if info.main {
                (self.shm.input(0), self.shm.input(1))
            } else if side == Some(i) && keyed {
                (self.shm.side(0), self.shm.side(1))
            } else {
                // Auch wenn ein Plugin in seinen Eingang schreibt.
                for buf in port.iter_mut() {
                    buf[..frames].fill(0.0);
                }
                continue;
            };
            let get = |w: &AtomicU32| f32::from_bits(w.load(Ordering::Relaxed));
            if let [mono] = port.as_mut_slice() {
                for ((dst, l), r) in mono[..frames].iter_mut().zip(l).zip(r) {
                    *dst = (get(l) + get(r)) * 0.5;
                }
                continue;
            }
            for (buf, src) in port.iter_mut().zip([l, r]) {
                for (dst, src) in buf[..frames].iter_mut().zip(src) {
                    *dst = get(src);
                }
            }
        }
    }

    /// Kopiert die Ausgänge heraus, Mono auf beide Seiten.
    fn write_output(&self, outputs: &PortBuffers, frames: usize) {
        for (i, (port, info)) in outputs.iter().zip(&self.ports.outputs).enumerate() {
            let extra = self.ports.extra().position(|e| e == i);
            if !info.main && extra.is_none() {
                continue;
            }
            for ch in 0..CHANNELS {
                let Some(buf) = port.get(ch as usize).or(port.first()) else {
                    break;
                };
                let to = match extra {
                    Some(n) => self.shm.extra(n as u32, ch),
                    None => self.shm.output(ch),
                };
                for (dst, src) in to.iter().zip(&buf[..frames]) {
                    dst.store(src.to_bits(), Ordering::Relaxed);
                }
            }
        }
    }

    /// Alle Parameter Werte. Die Automation kommt zuerst: liegt sie noch aus der Zeit vor einer
    /// Pause im Ring, gewinnt der Wert, den der Nutzer danach gesetzt hat.
    fn take_values(&self, processor: &mut impl Processor) {
        self.take_automation(processor);
        self.take_params(processor);
    }

    fn take_params(&self, processor: &mut impl Processor) {
        if let Ok(mut queue) = self.mailbox.try_lock() {
            let n = queue.len().min(EVENTS_PER_BLOCK);
            // Noch unter der Sperre, sonst sähe das Sichern eine leere Schlange zu früh.
            self.signals.applying.store(n > 0, Ordering::Release);
            for (id, value) in queue.drain(..n) {
                processor.param(id, value);
            }
        }
    }

    /// Holt die Werte der Automation aus dem Ring, sie gelten ab dem Anfang des Blocks. Kommen
    /// nach einem Ausfall mehrere für denselben Parameter, gilt der letzte.
    fn take_automation(&self, processor: &mut impl Processor) {
        let header = self.shm.header();
        let write = header.param_write.load(Ordering::Acquire);
        let read = header.param_read.load(Ordering::Relaxed);
        let count = write.wrapping_sub(read).min(PARAM_RING as u32);
        for i in 0..count {
            let word = self.shm.param(read.wrapping_add(i)).load(Ordering::Relaxed);
            let (id, part) = unpack_param(word);
            let Some(range) = self
                .ranges
                .binary_search_by_key(&id, |r| r.id)
                .ok()
                .and_then(|at| self.ranges.get(at))
            else {
                continue;
            };
            processor.param(id, range.value(part));
        }
        header.param_read.store(write, Ordering::Release);
    }

    /// Holt Noten und Regler der Tastatur aus dem Ring. Ihre Zeiten dürfen nicht fallen, das verlangt CLAP.
    fn take_notes(&self, processor: &mut impl Processor, panic: &mut u32, frames: u32) {
        let header = self.shm.header();
        let wanted = header.note_panic.load(Ordering::Acquire);
        let write = header.note_write.load(Ordering::Acquire);
        let mut read = header.note_read.load(Ordering::Relaxed);
        let event = |at| PackedEvent::unpack(self.shm.note(at).load(Ordering::Relaxed));
        if wanted != *panic {
            *panic = wanted;
            // Noten von vor dem Loslassen klängen sonst danach weiter.
            let skip = header
                .note_panic_at
                .load(Ordering::Relaxed)
                .wrapping_sub(read);
            let skip = if skip <= write.wrapping_sub(read) {
                skip.min(NOTE_RING as u32)
            } else {
                0
            };
            processor.panic();
            for i in 0..skip {
                // Ein Rad in der Mitte meldet sich nicht noch einmal.
                if let Some(PackedEvent::Control(control)) = event(read.wrapping_add(i)) {
                    processor.control(control, 0);
                }
            }
            read = read.wrapping_add(skip);
        }
        let count = write.wrapping_sub(read).min(NOTE_RING as u32);
        let mut time = 0;
        for i in 0..count {
            let Some(event) = event(read.wrapping_add(i)) else {
                continue;
            };
            time = event.offset().min(frames - 1).max(time);
            match event {
                PackedEvent::Note(note) => processor.note(note, time),
                PackedEvent::Control(control) => processor.control(control, time),
            }
        }
        header.note_read.store(write, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automation_covers_the_range_and_steps_land_on_whole_values() {
        let range = |stepped| Range {
            id: 1,
            min: -3.0,
            max: 2.0,
            stepped,
        };
        assert_eq!(range(false).value(0.0), -3.0);
        assert_eq!(range(false).value(1.0), 2.0);
        assert_eq!(range(false).value(0.5), -0.5);
        assert_eq!(range(true).value(0.55), 0.0);
    }

    fn args(list: &[&str]) -> Option<HostArgs> {
        parse_args(list.iter().map(std::ffi::OsString::from))
    }

    #[test]
    fn host_args_need_every_value() {
        let full = [
            "--plugin",
            "/p/x.clap",
            "--id",
            "org.x",
            "--sample-rate",
            "48000",
            "--shm-fd",
            "5",
            "--control-fd",
            "6",
        ];
        let got = args(&full).unwrap();
        assert_eq!(got.plugin, PathBuf::from("/p/x.clap"));
        assert_eq!(got.id, "org.x");
        assert_eq!(got.sample_rate, 48_000.0);
        assert_eq!((got.shm_fd, got.control_fd, got.offline), (5, 6, false));
        let mut offline = full.to_vec();
        offline.extend(["--offline", "1"]);
        assert!(args(&offline).unwrap().offline);
        for skip in 0..full.len() / 2 {
            let mut partial = full.to_vec();
            partial.drain(skip * 2..skip * 2 + 2);
            assert!(args(&partial).is_none(), "{partial:?}");
        }
        let mut bad = full;
        bad[5] = "NaN";
        assert!(args(&bad).is_none());
        bad = full;
        bad[7] = "1";
        assert!(args(&bad).is_none(), "stdout als Speicher");
        assert!(args(&["--bogus", "1"]).is_none());
    }
}
