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

use std::ffi::CString;
use std::io::{BufReader, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use clack_extensions::audio_ports::{AudioPortFlags, AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::gui::{GuiApiType, GuiConfiguration, GuiSize, PluginGui, Window};
use clack_extensions::latency::PluginLatency;
use clack_extensions::note_ports::{NoteDialect, NotePortInfoBuffer, PluginNotePorts};
use clack_extensions::params::{ParamInfoBuffer, ParamInfoFlags, PluginParams};
use clack_extensions::posix_fd::{FdFlags, PluginPosixFd};
use clack_extensions::render::{PluginRender, RenderMode};
use clack_extensions::state::PluginState;
use clack_extensions::timer::PluginTimer;
use clack_host::events::event_types::{
    MidiEvent, NoteChokeEvent, NoteOffEvent, NoteOnEvent, ParamValueEvent, TransportEvent,
    TransportFlags,
};
use clack_host::events::{EventFlags, EventHeader, Match};
use clack_host::prelude::*;
use clack_host::utils::{BeatTime, SecondsTime};
use rustix::event::{PollFd, PollFlags};
use rustix::io::FdFlags as DescriptorFlags;
use rustix::process::{Resource, Rlimit, setrlimit};
use rustix::thread::futex;

use crate::control::{Caps, MAX_PARAMS, MAX_STATE, ParamInfo, Reply, Request, Status, read_line};
use crate::host_callbacks::{Host, HostAudio, HostMain, HostShared, Signals, Watches};
use crate::shm::{
    NOTE_RING, PARAM_RING, PackedNote, RESULT_BAD_BLOCK, RESULT_OK, RESULT_PLUGIN_ERROR,
    SharedBlock, now_ns, unpack_param,
};
use crate::x11::{HostWindow, WindowEvent};

/// Kanäle je Richtung zwischen DAW und Host.
pub const CHANNELS: u32 = 2;
/// So viele Anschlüsse je Richtung und Kanäle je Anschluss werden bedient.
const MAX_PORTS: u32 = 64;
const MAX_PORT_CHANNELS: u32 = 64;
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
type Mailbox = Mutex<Vec<(u32, f64)>>;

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

    // SAFETY: Vertrag von `run`: eigener Host Prozess.
    let started = unsafe { start(&args, shm.layout().max_frames) };
    let mut plugin = match started {
        Ok(plugin) => plugin,
        Err(reply) => {
            send(&reply);
            return ExitCode::from(2);
        }
    };
    let mailbox: Arc<Mailbox> = Arc::new(Mutex::new(Vec::with_capacity(1024)));
    if let Err(e) = plugin.start_audio(&shm, &mailbox) {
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
    let clean = main_loop(&mut plugin, &mut reader, &mut send, &shm, &mailbox);
    plugin.close_gui();
    plugin.stop_audio(&shm);
    if clean {
        send(&Reply::Bye);
    }
    // Instanz und Eintrag werden nicht freigegeben: der Prozess endet ohnehin, und ein Plugin,
    // das erst beim Zerstören abstürzt, soll das saubere Ende nicht verderben.
    std::process::exit(0)
}

/// Die Schleife des Haupt Threads. `true` nach `shutdown`, `false` wenn der Kanal zu ist.
fn main_loop(
    plugin: &mut Loaded,
    reader: &mut BufReader<UnixStream>,
    send: &mut impl FnMut(&Reply) -> bool,
    shm: &Arc<SharedBlock>,
    mailbox: &Arc<Mailbox>,
) -> bool {
    loop {
        // Was der letzte Durchlauf im Puffer ließ, meldet `poll` nicht mehr.
        let buffered = !reader.buffer().is_empty()
            || plugin.window.as_ref().is_some_and(HostWindow::has_buffered);
        let ready = wait(plugin, reader.get_ref(), buffered);
        plugin.signals.drain();
        plugin.serve_callbacks(shm, mailbox);
        plugin.serve_window(ready.window);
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
            Some(request) => answer(plugin, request, reader, send, mailbox),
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
fn wait(plugin: &Loaded, control: &UnixStream, buffered: bool) -> Ready {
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

/// Beantwortet eine Anfrage. `false`, wenn der Kanal nicht mehr geht.
fn answer(
    plugin: &mut Loaded,
    request: Request,
    reader: &mut BufReader<UnixStream>,
    send: &mut impl FnMut(&Reply) -> bool,
    mailbox: &Mailbox,
) -> bool {
    let result = |r: Result<(), String>| r.map_or_else(Reply::Error, |()| Reply::Ok);
    match request {
        Request::Params => {
            plugin.params().into_iter().all(|p| send(&Reply::Param(p))) && send(&Reply::End)
        }
        Request::Set { id, value } => {
            if !plugin.param_ids.contains(&id) {
                return send(&Reply::Error(format!("unbekannter Parameter {id}")));
            }
            let mut queue = mailbox.lock().unwrap_or_else(|e| e.into_inner());
            // Nur der letzte Wert je Parameter zählt, so bleibt die Schlange kurz.
            match queue.iter_mut().find(|(i, _)| *i == id) {
                Some(entry) => entry.1 = value,
                None => queue.push((id, value)),
            }
            drop(queue);
            send(&Reply::Ok)
        }
        Request::Latency => send(&Reply::Latency(plugin.latency())),
        Request::Status => {
            let status = Status {
                latency: plugin.latency(),
                gui_open: plugin.gui.is_some(),
                changed: plugin.signals.changed.swap(false, Ordering::AcqRel),
            };
            send(&Reply::Status(status))
        }
        Request::SaveState => {
            settle_params(plugin, mailbox);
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
        Request::OpenGui(title) => send(&result(plugin.open_gui(&title))),
        Request::CloseGui => {
            plugin.close_gui();
            send(&Reply::Ok)
        }
        Request::Shutdown => true,
    }
}

/// Der Audio Thread und sein Ende.
struct AudioThread {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<StoppedPluginAudioProcessor<Host>>,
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

/// Wie das Plugin Noten versteht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Notes {
    Clap,
    Midi,
}

/// Das offene Fenster des Plugins.
struct Gui {
    ext: PluginGui,
    resizable: bool,
}

/// Eine geladene, aktivierte Instanz.
struct Loaded {
    instance: PluginInstance<Host>,
    config: PluginAudioConfiguration,
    processor: Option<StoppedPluginAudioProcessor<Host>>,
    audio: Option<AudioThread>,
    ports: Ports,
    notes: Option<Notes>,
    signals: Arc<Signals>,
    watches: Rc<Watches>,
    params_ext: Option<PluginParams>,
    latency_ext: Option<PluginLatency>,
    state_ext: Option<PluginState>,
    gui_ext: Option<PluginGui>,
    timer_ext: Option<PluginTimer>,
    fd_ext: Option<PluginPosixFd>,
    param_ids: Vec<u32>,
    gui: Option<Gui>,
    window: Option<HostWindow>,
}

impl Loaded {
    fn caps(&mut self) -> Caps {
        let handle = self.instance.plugin_handle();
        let gui = self
            .gui_ext
            .is_some_and(|ext| gui_configs().any(|c| ext.is_api_supported(&handle, c)));
        Caps {
            gui,
            notes: self.notes.is_some(),
            state: self.state_ext.is_some(),
        }
    }

    fn latency(&mut self) -> u32 {
        // `clap.latency` darf nur im aktiven Zustand gefragt werden.
        if !self.instance.is_active() {
            return 0;
        }
        let Some(ext) = self.latency_ext else {
            return 0;
        };
        ext.get(&self.instance.plugin_handle())
            .min(crate::control::MAX_LATENCY)
    }

    fn params(&mut self) -> Vec<ParamInfo> {
        let Some(ext) = self.params_ext else {
            return Vec::new();
        };
        let handle = self.instance.plugin_handle();
        let count = ext.count(&handle).min(MAX_PARAMS as u32);
        let mut out = Vec::new();
        let mut buffer = ParamInfoBuffer::new();
        let mut text = [0u8; 256];
        for index in 0..count {
            let Some(info) = ext.get_info(&handle, index, &mut buffer) else {
                continue;
            };
            let finite = [info.min_value, info.max_value, info.default_value]
                .iter()
                .all(|v| v.is_finite());
            if !finite || info.min_value > info.max_value {
                continue;
            }
            let value = ext
                .get_value(&handle, info.id)
                .filter(|v| v.is_finite())
                .unwrap_or(info.default_value);
            let shown = ext
                .value_to_text(&handle, info.id, value, &mut text)
                .map(|t| String::from_utf8_lossy(t).into_owned())
                .unwrap_or_default();
            out.push(ParamInfo {
                id: info.id.get(),
                name: String::from_utf8_lossy(info.name).into_owned(),
                min: info.min_value,
                max: info.max_value,
                default: info.default_value,
                value,
                stepped: info.flags.contains(ParamInfoFlags::IS_STEPPED),
                hidden: info
                    .flags
                    .intersects(ParamInfoFlags::IS_HIDDEN | ParamInfoFlags::IS_READONLY),
                automatable: info.flags.contains(ParamInfoFlags::IS_AUTOMATABLE),
                text: shown,
            });
        }
        out
    }

    /// Die Bereiche für die Automation. Sie dürfen sich nur ändern, solange das Plugin nicht aktiv
    /// ist, der Audio Thread liest sie deshalb einmal beim Start.
    fn ranges(&mut self) -> Vec<Range> {
        let mut out: Vec<Range> = self
            .params()
            .into_iter()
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

    fn save_state(&mut self) -> Result<Vec<u8>, String> {
        let ext = self.state_ext.ok_or("Plugin sichert keinen Zustand")?;
        let mut out = Capped(Vec::new());
        ext.save(&self.instance.plugin_handle(), &mut out)
            .map_err(|e| e.to_string())?;
        Ok(out.0)
    }

    fn load_state(&mut self, data: &[u8]) -> Result<(), String> {
        let ext = self.state_ext.ok_or("Plugin lädt keinen Zustand")?;
        ext.load(&self.instance.plugin_handle(), &mut &data[..])
            .map_err(|e| e.to_string())
    }

    /// Startet den Audio Thread mit dem aktivierten Prozessor.
    fn start_audio(
        &mut self,
        shm: &Arc<SharedBlock>,
        mailbox: &Arc<Mailbox>,
    ) -> Result<(), String> {
        let processor = self.processor.take().ok_or("Plugin ist nicht aktiv")?;
        let ranges = self.ranges();
        let stop = Arc::new(AtomicBool::new(false));
        let audio = AudioLoop {
            shm: shm.clone(),
            mailbox: mailbox.clone(),
            stop: stop.clone(),
            signals: self.signals.clone(),
            ports: self.ports.clone(),
            notes: self.notes,
            params_ext: self.params_ext,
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
        self.audio = Some(AudioThread { stop, handle });
        Ok(())
    }

    /// Hält den Audio Thread an und deaktiviert die Instanz.
    fn stop_audio(&mut self, shm: &SharedBlock) {
        let Some(audio) = self.audio.take() else {
            return;
        };
        audio.stop.store(true, Ordering::Release);
        let _ = futex::wake(&shm.header().request, futex::Flags::empty(), 1);
        if let Ok(stopped) = audio.handle.join() {
            self.instance.deactivate(stopped);
        }
    }

    /// Bedient, was das Plugin über [`Signals`] verlangt hat.
    fn serve_callbacks(&mut self, shm: &Arc<SharedBlock>, mailbox: &Arc<Mailbox>) {
        if self.signals.callback.swap(false, Ordering::AcqRel) {
            self.instance.call_on_main_thread_callback();
        }
        if self.signals.restart.swap(false, Ordering::AcqRel) {
            self.stop_audio(shm);
            let restarted = self
                .instance
                .activate(|_, _| HostAudio, self.config)
                .map_err(|e| e.to_string())
                .and_then(|p| {
                    self.processor = Some(p);
                    self.start_audio(shm, mailbox)
                });
            if let Err(e) = restarted {
                eprintln!("Plugin nach Neustart nicht aktivierbar: {e}");
                std::process::exit(3);
            }
        }
        if self.signals.gui_closed.swap(false, Ordering::AcqRel) {
            self.close_gui();
        }
        if let Some(size) = self.signals.take_gui_size()
            && let (Some(gui), Some(window)) = (&self.gui, &mut self.window)
            && window
                .resize((size.width, size.height), gui.resizable)
                .is_err()
        {
            self.close_gui();
        }
    }

    /// Ereignisse des Fensters: schließen, oder die neue Größe ans Plugin geben.
    fn serve_window(&mut self, readable: bool) {
        let Some(window) = &mut self.window else {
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
                WindowEvent::Close => return self.close_gui(),
                WindowEvent::Resized(width, height) => {
                    let Some(gui) = self.gui.as_ref().filter(|g| g.resizable) else {
                        continue;
                    };
                    let handle = self.instance.plugin_handle();
                    let wanted = GuiSize { width, height };
                    let size = gui.ext.adjust_size(&handle, wanted).unwrap_or(wanted);
                    let _ = gui.ext.set_size(&handle, size);
                }
            }
        }
    }

    /// Zeitgeber und Deskriptoren des Plugins.
    fn serve_watches(&mut self, ready: &[(RawFd, FdFlags)]) {
        if let Some(ext) = self.fd_ext {
            for &(fd, flags) in ready {
                if self.watches.has_fd(fd) {
                    ext.on_fd(&self.instance.plugin_handle(), fd, flags);
                }
            }
        }
        if let Some(ext) = self.timer_ext {
            for id in self.watches.due(Instant::now()) {
                if self.watches.has_timer(id) {
                    ext.on_timer(&self.instance.plugin_handle(), id);
                }
            }
        }
    }

    /// Öffnet die Oberfläche: eingebettet in ein eigenes X11 Fenster, sonst als freies Fenster
    /// des Plugins. Ist sie schon offen, kommt das Fenster nach vorn.
    fn open_gui(&mut self, title: &str) -> Result<(), String> {
        let ext = self.gui_ext.ok_or("Plugin hat kein Fenster")?;
        if self.gui.is_some() {
            if let Some(window) = &mut self.window {
                window.show().map_err(|e| e.to_string())?;
            } else {
                let _ = ext.show(&self.instance.plugin_handle());
            }
            return Ok(());
        }
        let handle = self.instance.plugin_handle();
        let config = gui_configs()
            .find(|c| ext.is_api_supported(&handle, *c))
            .ok_or("Plugin Fenster brauchen X11 oder XWayland")?;
        ext.create(&handle, config).map_err(|e| e.to_string())?;
        let opened = if config.is_floating {
            if let Ok(title) = CString::new(title) {
                ext.suggest_title(&handle, &title);
            }
            // Manche Plugins melden hier einen Fehler, obwohl ihr Fenster offen ist.
            let _ = ext.show(&handle);
            Ok((None, false))
        } else {
            embed(&ext, &handle, title).map(|(w, resizable)| (Some(w), resizable))
        };
        match opened {
            Ok((window, resizable)) => {
                self.window = window;
                self.gui = Some(Gui { ext, resizable });
                Ok(())
            }
            Err(e) => {
                ext.destroy(&handle);
                Err(e)
            }
        }
    }

    /// Schließt die Oberfläche. Das Plugin gibt sie frei, bevor das Fenster verschwindet.
    fn close_gui(&mut self) {
        if let Some(gui) = self.gui.take() {
            let handle = self.instance.plugin_handle();
            let _ = gui.ext.hide(&handle);
            gui.ext.destroy(&handle);
            // Wer das Fenster schließt, hat meist etwas verstellt. Nicht jedes Plugin meldet es.
            self.signals.changed.store(true, Ordering::Release);
        }
        self.window = None;
    }
}

/// Fenster Arten in der Reihenfolge, in der sie versucht werden.
fn gui_configs() -> impl Iterator<Item = GuiConfiguration<'static>> {
    let x11 = HostWindow::available();
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    [
        (x11, GuiApiType::X11, false),
        (x11, GuiApiType::X11, true),
        (wayland, GuiApiType::WAYLAND, true),
    ]
    .into_iter()
    .filter(|(available, ..)| *available)
    .map(|(_, api_type, is_floating)| GuiConfiguration {
        api_type,
        is_floating,
    })
}

/// Legt ein Fenster in der Größe des Plugins an und bettet die Oberfläche ein.
fn embed(
    ext: &PluginGui,
    handle: &PluginMainThreadHandle,
    title: &str,
) -> Result<(HostWindow, bool), String> {
    let size = ext.get_size(handle).unwrap_or(DEFAULT_GUI);
    let resizable = ext.can_resize(handle);
    let mut window = HostWindow::create(title, (size.width, size.height), resizable)
        .map_err(|e| format!("Fenster nicht anlegbar: {e}"))?;
    window.show().map_err(|e| e.to_string())?;
    let parent = Window::from_x11_handle(window.id().into());
    // SAFETY: Das Fenster lebt, bis `close_gui` die Oberfläche zerstört hat, erst danach schließt
    // der Drop von `HostWindow` die Verbindung. Im Fehlerfall zerstört `open_gui` die Oberfläche
    // gleich, das Plugin bekommt die Kennung dann nicht mehr zu sehen.
    unsafe { ext.set_parent(handle, parent) }.map_err(|e| e.to_string())?;
    let _ = ext.show(handle);
    Ok((window, resizable))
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

/// Lädt die Datei, legt die Instanz an, prüft die Anschlüsse und aktiviert sie.
///
/// # Safety
///
/// Wie [`run`]: fremder Code, nur im eigenen Host Prozess.
unsafe fn start(args: &HostArgs, max_frames: u32) -> Result<Loaded, Reply> {
    let error = |text: String| Reply::Error(text);
    // SAFETY: Vertrag von `start`. Der Eintrag wird nie freigegeben (der Prozess endet mit
    // `exit`), er lebt also länger als die Instanz.
    let entry = unsafe { PluginEntry::load(&args.plugin) }.map_err(|e| {
        error(format!(
            "{} ist kein ladbares CLAP: {e}",
            args.plugin.display()
        ))
    })?;
    let id = CString::new(args.id.as_str()).map_err(|_| error("ID mit NUL".into()))?;
    let factory = entry
        .get_plugin_factory()
        .ok_or_else(|| error("keine Plugin Fabrik".into()))?;
    let known = factory
        .plugin_descriptors()
        .any(|d| d.id() == Some(id.as_c_str()));
    if !known {
        return Err(error(format!("Plugin {} nicht in der Datei", args.id)));
    }
    let host_info = HostInfo::new(
        "Arpeo",
        "Arpeo",
        "https://github.com/jona1502/rustdaw",
        "0.1.0",
    )
    .map_err(|e| error(e.to_string()))?;
    let signals = Signals::new().map_err(error)?;
    let watches: Rc<Watches> = Rc::default();
    let main = HostMain {
        signals: signals.clone(),
        watches: watches.clone(),
    };
    let shared = HostShared(signals.clone());
    let mut instance =
        PluginInstance::<Host>::new(|_| shared, |_| main, &entry, id.as_c_str(), &host_info)
            .map_err(|e| error(format!("Instanz nicht anlegbar: {e}")))?;
    std::mem::forget(entry);

    let handle = instance.plugin_handle();
    let ports = read_ports(&handle)?;
    let notes = read_notes(&handle);
    if args.offline
        && let Some(render) = handle.get_extension::<PluginRender>()
    {
        let _ = render.set(&handle, RenderMode::Offline);
    }
    let params_ext = handle.get_extension();
    let latency_ext = handle.get_extension();
    let state_ext = handle.get_extension();
    let gui_ext = handle.get_extension();
    let timer_ext = handle.get_extension();
    let fd_ext = handle.get_extension();
    let config = PluginAudioConfiguration {
        sample_rate: args.sample_rate,
        min_frames_count: 1,
        max_frames_count: max_frames,
    };
    let processor = instance
        .activate(|_, _| HostAudio, config)
        .map_err(|e| error(format!("Aktivieren fehlgeschlagen: {e}")))?;
    let mut loaded = Loaded {
        instance,
        config,
        processor: Some(processor),
        audio: None,
        ports,
        notes,
        signals,
        watches,
        params_ext,
        latency_ext,
        state_ext,
        gui_ext,
        timer_ext,
        fd_ext,
        param_ids: Vec::new(),
        gui: None,
        window: None,
    };
    loaded.param_ids = loaded.params().iter().map(|p| p.id).collect();
    Ok(loaded)
}

/// Liest die Audio Anschlüsse. Ohne einen Ausgang ist das Plugin hier nicht zu gebrauchen.
fn read_ports(handle: &PluginMainThreadHandle) -> Result<Ports, Reply> {
    let unsupported = |text: String| Reply::Unsupported(text);
    let ext = handle
        .get_extension::<PluginAudioPorts>()
        .ok_or_else(|| unsupported("keine Audio Anschlüsse".into()))?;
    let mut buffer = AudioPortInfoBuffer::new();
    let mut read = |is_input: bool| -> Result<Vec<Port>, Reply> {
        let count = ext.count(handle, is_input);
        if count > MAX_PORTS {
            return Err(unsupported(format!("{count} Audio Anschlüsse")));
        }
        let mut ports = Vec::new();
        for index in 0..count {
            let info = ext
                .get(handle, index, is_input, &mut buffer)
                .ok_or_else(|| unsupported("Audio Anschluss nicht lesbar".into()))?;
            if info.channel_count > MAX_PORT_CHANNELS {
                return Err(unsupported(format!("{} Kanäle", info.channel_count)));
            }
            ports.push(Port {
                channels: info.channel_count as usize,
                main: info.flags.contains(AudioPortFlags::IS_MAIN),
            });
        }
        // Genau ein Haupt Anschluss: der erste so markierte, sonst der erste.
        let main = ports.iter().position(|p| p.main).unwrap_or(0);
        for (i, port) in ports.iter_mut().enumerate() {
            port.main = i == main;
        }
        Ok(ports)
    };
    let ports = Ports {
        inputs: read(true)?,
        outputs: read(false)?,
    };
    if !ports.outputs.iter().any(|p| p.main && p.channels > 0) {
        return Err(unsupported("kein Audio Ausgang".into()));
    }
    Ok(ports)
}

/// Ob und wie das Plugin Noten annimmt.
fn read_notes(handle: &PluginMainThreadHandle) -> Option<Notes> {
    let ext = handle.get_extension::<PluginNotePorts>()?;
    if ext.count(handle, true) == 0 {
        return None;
    }
    let mut buffer = NotePortInfoBuffer::new();
    let info = ext.get(handle, 0, true, &mut buffer)?;
    if info.supported_dialects.supports(NoteDialect::Clap) {
        Some(Notes::Clap)
    } else if info.supported_dialects.supports(NoteDialect::Midi) {
        Some(Notes::Midi)
    } else {
        None
    }
}

/// Legt eine Note als Ereignis in der Sprache des Plugins ab.
fn push_note(events: &mut EventBuffer, notes: Notes, note: PackedNote, time: u32) {
    let pckn = Pckn::new(0u16, 0u16, u16::from(note.key), Match::All);
    let velocity = f64::from(note.velocity);
    match (notes, note.on) {
        (Notes::Clap, true) => events.push(&NoteOnEvent::new(time, pckn, velocity)),
        (Notes::Clap, false) => events.push(&NoteOffEvent::new(time, pckn, 0.0)),
        (Notes::Midi, on) => {
            // Anschlag 0 hieße in MIDI Loslassen.
            let value = ((velocity * 127.0).round() as u8).clamp(1, 127);
            let data = if on {
                [0x90, note.key, value]
            } else {
                [0x80, note.key, 0]
            };
            events.push(&MidiEvent::new(time, 0, data));
        }
    }
}

/// Lässt alle Noten los.
fn push_panic(events: &mut EventBuffer, notes: Notes) {
    match notes {
        Notes::Clap => events.push(&NoteChokeEvent::new(0, Pckn::match_all())),
        Notes::Midi => {
            // Alle Noten aus, alle Klänge aus.
            for controller in [123, 120] {
                events.push(&MidiEvent::new(0, 0, [0xb0, controller, 0]));
            }
        }
    }
}

/// Der Transport aus dem Kopf des geteilten Speichers.
fn transport(shm: &SharedBlock) -> TransportEvent {
    let header = shm.header();
    let get = |w: &AtomicU64| {
        let v = f64::from_bits(w.load(Ordering::Relaxed));
        if v.is_finite() { v } else { 0.0 }
    };
    let tempo = get(&header.tempo);
    let mut flags = TransportFlags::HAS_SECONDS_TIMELINE;
    flags.set(
        TransportFlags::HAS_TEMPO | TransportFlags::HAS_BEATS_TIMELINE,
        tempo > 0.0,
    );
    flags.set(
        TransportFlags::IS_PLAYING,
        header.playing.load(Ordering::Relaxed) != 0,
    );
    let beats = get(&header.beats);
    let bar = (beats / 4.0).floor();
    TransportEvent {
        header: EventHeader::new_core(0, EventFlags::empty()),
        flags: flags | TransportFlags::HAS_TIME_SIGNATURE,
        song_pos_beats: BeatTime::from_float(beats),
        song_pos_seconds: SecondsTime::from_float(get(&header.seconds)),
        tempo,
        tempo_inc: 0.0,
        loop_start_beats: BeatTime::from_int(0),
        loop_end_beats: BeatTime::from_int(0),
        loop_start_seconds: SecondsTime::from_int(0),
        loop_end_seconds: SecondsTime::from_int(0),
        bar_start: BeatTime::from_float(bar * 4.0),
        bar_number: bar as i32,
        time_signature_numerator: 4,
        time_signature_denominator: 4,
    }
}

/// Wartet, bis der Audio Thread alle gesetzten Parameter übergeben hat, sonst fehlten sie im
/// gesicherten Zustand. Begrenzt, falls er hängt.
fn settle_params(plugin: &Loaded, mailbox: &Mailbox) {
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
    notes: Option<Notes>,
    params_ext: Option<PluginParams>,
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
    /// Wartet auf Blöcke, verarbeitet sie und meldet sie fertig. Allokiert nur vor der Schleife,
    /// abgesehen von einem Plugin, das mehr Ereignisse meldet, als der Puffer vorsieht.
    fn run(
        self,
        processor: StoppedPluginAudioProcessor<Host>,
    ) -> StoppedPluginAudioProcessor<Host> {
        crate::host_callbacks::mark_audio_thread();
        let header = self.shm.header();
        let tid = rustix::thread::gettid().as_raw_nonzero().get() as u32;
        header.host_tid.store(tid, Ordering::Release);
        let max = self.shm.layout().max_frames as usize;
        let mut inputs = buffers(&self.ports.inputs, max);
        let mut outputs = buffers(&self.ports.outputs, max);
        let channels = |b: &PortBuffers| b.iter().map(Vec::len).sum::<usize>();
        let mut in_ports = AudioPorts::with_capacity(channels(&inputs), inputs.len());
        let mut out_ports = AudioPorts::with_capacity(channels(&outputs), outputs.len());
        let mut events = EventBuffer::with_capacity(NOTE_RING + PARAM_RING + EVENTS_PER_BLOCK);
        let mut reported = EventBuffer::with_capacity(1024);
        let idle = futex::Timespec {
            tv_sec: 0,
            tv_nsec: IDLE_WAIT_NS,
        };
        let mut steady: u64 = 0;
        // Nicht der aktuelle Stand: ein Loslassen von vor dem Start dieses Threads gilt auch hier.
        let mut panic = 0;

        let mut processor = match processor.start_processing() {
            Ok(started) => started,
            Err(_) => {
                eprintln!("Plugin startet die Verarbeitung nicht");
                std::process::exit(3);
            }
        };
        // Nicht `request` lesen: die DAW darf den ersten Block schon nach `ready` anfordern, bevor
        // dieser Thread hier ankommt. `done` schreibt nur der Host, das ist der letzte fertige
        // Block.
        let mut seen = header.done.load(Ordering::Acquire);
        while !self.stop.load(Ordering::Acquire) {
            let request = header.request.load(Ordering::Acquire);
            if request == seen {
                let waited = futex::wait(&header.request, futex::Flags::empty(), seen, Some(&idle));
                if waited == Err(rustix::io::Errno::TIMEDOUT) {
                    self.flush_params(&mut processor, &mut events, &mut reported);
                }
                continue;
            }
            header.woke_ns.store(now_ns(), Ordering::Relaxed);
            let frames = header.frames.load(Ordering::Relaxed) as usize;
            let result = if frames == 0 || frames > max {
                RESULT_BAD_BLOCK
            } else {
                self.read_input(&mut inputs, frames);
                events.clear();
                self.take_values(&mut events);
                self.take_notes(&mut events, &mut panic, frames as u32);
                let input_audio = in_ports.with_input_buffers(inputs.iter_mut().map(|port| {
                    AudioPortBuffer {
                        latency: 0,
                        channels: AudioPortBufferType::f32_input_only(
                            port.iter_mut()
                                .map(|b| InputChannel::variable(&mut b[..frames])),
                        ),
                    }
                }));
                let mut output_audio =
                    out_ports.with_output_buffers(outputs.iter_mut().map(|port| AudioPortBuffer {
                        latency: 0,
                        channels: AudioPortBufferType::f32_output_only(
                            port.iter_mut().map(|b| &mut b[..frames]),
                        ),
                    }));
                reported.clear();
                let status = processor.process(
                    &input_audio,
                    &mut output_audio,
                    &events.as_input(),
                    &mut reported.as_output(),
                    Some(steady),
                    Some(&transport(&self.shm)),
                );
                self.signals.applying.store(false, Ordering::Release);
                steady = steady.wrapping_add(frames as u64);
                self.note_changes(&reported);
                if status.is_ok() {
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
        processor.stop_processing()
    }

    /// Kopiert den Eingang in den Haupt Anschluss, alle anderen bleiben still.
    fn read_input(&self, inputs: &mut PortBuffers, frames: usize) {
        for (port, info) in inputs.iter_mut().zip(&self.ports.inputs) {
            if !info.main {
                continue;
            }
            let (l, r) = (self.shm.input(0), self.shm.input(1));
            let get = |w: &std::sync::atomic::AtomicU32| f32::from_bits(w.load(Ordering::Relaxed));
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

    /// Kopiert den Haupt Ausgang heraus, Mono auf beide Seiten.
    fn write_output(&self, outputs: &PortBuffers, frames: usize) {
        let main = outputs
            .iter()
            .zip(&self.ports.outputs)
            .find(|(_, p)| p.main);
        let Some((port, _)) = main else {
            return;
        };
        for ch in 0..CHANNELS {
            let Some(buf) = port.get(ch as usize).or(port.first()) else {
                return;
            };
            for (dst, src) in self.shm.output(ch).iter().zip(&buf[..frames]) {
                dst.store(src.to_bits(), Ordering::Relaxed);
            }
        }
    }

    /// Alle Parameter Werte. Die Automation kommt zuerst: liegt sie noch aus der Zeit vor einer
    /// Pause im Ring, gewinnt der Wert, den der Nutzer danach gesetzt hat.
    fn take_values(&self, events: &mut EventBuffer) {
        self.take_automation(events);
        self.take_params(events);
    }

    fn take_params(&self, events: &mut EventBuffer) {
        if let Ok(mut queue) = self.mailbox.try_lock() {
            let n = queue.len().min(EVENTS_PER_BLOCK);
            // Noch unter der Sperre, sonst sähe das Sichern eine leere Schlange zu früh.
            self.signals.applying.store(n > 0, Ordering::Release);
            for (id, value) in queue.drain(..n) {
                events.push(&ParamValueEvent::new(
                    0,
                    ClapId::new(id),
                    Pckn::match_all(),
                    value,
                ));
            }
        }
    }

    /// Holt die Werte der Automation aus dem Ring, sie gelten ab dem Anfang des Blocks. Kommen
    /// nach einem Ausfall mehrere für denselben Parameter, gilt der letzte.
    fn take_automation(&self, events: &mut EventBuffer) {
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
            events.push(&ParamValueEvent::new(
                0,
                ClapId::new(id),
                Pckn::match_all(),
                range.value(part),
            ));
        }
        header.param_read.store(write, Ordering::Release);
    }

    /// Holt die Noten aus dem Ring. Ihre Zeiten dürfen nicht fallen, das verlangt CLAP.
    fn take_notes(&self, events: &mut EventBuffer, panic: &mut u32, frames: u32) {
        let header = self.shm.header();
        let wanted = header.note_panic.load(Ordering::Acquire);
        let write = header.note_write.load(Ordering::Acquire);
        let mut read = header.note_read.load(Ordering::Relaxed);
        if wanted != *panic {
            *panic = wanted;
            // Noten von vor dem Loslassen klängen sonst danach weiter.
            let skip = header
                .note_panic_at
                .load(Ordering::Relaxed)
                .wrapping_sub(read);
            if skip <= write.wrapping_sub(read) {
                read = read.wrapping_add(skip);
            }
            if let Some(notes) = self.notes {
                push_panic(events, notes);
            }
        }
        let count = write.wrapping_sub(read).min(NOTE_RING as u32);
        let mut time = 0;
        for i in 0..count {
            let word = self.shm.note(read.wrapping_add(i)).load(Ordering::Relaxed);
            let note = PackedNote::unpack(word);
            time = note.offset.min(frames - 1).max(time);
            if let Some(notes) = self.notes {
                push_note(events, notes, note, time);
            }
        }
        header.note_read.store(write, Ordering::Release);
    }

    /// Meldet das Plugin geänderte Parameter (jemand dreht in seinem Fenster), hat sich der
    /// Zustand geändert.
    fn note_changes(&self, reported: &EventBuffer) {
        if reported.is_empty() {
            return;
        }
        let changed = reported
            .iter()
            .any(|e| e.as_event::<ParamValueEvent>().is_some());
        if changed {
            self.signals.changed.store(true, Ordering::Release);
        }
    }

    /// Parameter ohne Block übergeben, etwa wenn die Wiedergabe der DAW steht.
    fn flush_params(
        &self,
        processor: &mut StartedPluginAudioProcessor<Host>,
        events: &mut EventBuffer,
        reported: &mut EventBuffer,
    ) {
        let Some(ext) = self.params_ext else {
            return;
        };
        events.clear();
        self.take_values(events);
        let asked = self.signals.flush.swap(false, Ordering::AcqRel);
        if events.is_empty() && !asked {
            return;
        }
        reported.clear();
        ext.flush_active(
            &mut processor.plugin_handle(),
            &events.as_input(),
            &mut reported.as_output(),
        );
        self.signals.applying.store(false, Ordering::Release);
        self.note_changes(reported);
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
