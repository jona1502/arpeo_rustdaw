//! Kind Seite des Plugin Prozesses (ADR 0023, Stufe 2): lädt genau eine Plugin Instanz und
//! verarbeitet Blöcke aus dem geteilten Speicher.
//!
//! Nur für das Programm `rustdaw-plugin-host` gedacht. Das Laden führt fremden Code aus, der
//! abstürzen oder hängen kann, deshalb läuft das nie im Prozess der DAW.
//!
//! Aufbau: der Haupt Thread besitzt die Plugin Instanz und bedient den Steuerkanal
//! ([`crate::control`]). Ein eigener Audio Thread wartet auf dem Futex `request` im geteilten
//! Speicher ([`crate::shm`]), verarbeitet einen Block und meldet ihn über `done`. Parameter, die
//! über den Steuerkanal kommen, gehen über einen kleinen Briefkasten als Ereignisse in den
//! nächsten Block.
//!
//! Stufe 2 nimmt nur Plugins mit genau einem Stereo Eingang und einem Stereo Ausgang. Alles
//! andere meldet [`Reply::Unsupported`].

use std::ffi::CString;
use std::io::{BufReader, Write};
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clack_extensions::audio_ports::{AudioPortInfoBuffer, PluginAudioPorts};
use clack_extensions::latency::PluginLatency;
use clack_extensions::params::{ParamInfoBuffer, PluginParams};
use clack_host::events::event_types::ParamValueEvent;
use clack_host::prelude::*;
use rustix::io::FdFlags;
use rustix::thread::futex;

use crate::control::{MAX_PARAMS, ParamInfo, Reply, Request, read_line};
use crate::shm::{RESULT_BAD_BLOCK, RESULT_OK, RESULT_PLUGIN_ERROR, SharedBlock, now_ns};

/// Kanäle je Richtung, die Stufe 2 unterstützt.
pub const CHANNELS: u32 = 2;
/// Höchstens so viele Parameter Änderungen gehen in einen Block, der Rest in den nächsten.
const EVENTS_PER_BLOCK: usize = 64;
/// So lange schläft der Audio Thread höchstens am Stück, bevor er nach dem Ende fragt.
const IDLE_WAIT_NS: i64 = 50_000_000;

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
}

/// Liest `--plugin <datei> --id <id> --sample-rate <hz> --shm-fd <n> --control-fd <n>`.
pub fn parse_args(mut args: impl Iterator<Item = std::ffi::OsString>) -> Option<HostArgs> {
    let (mut plugin, mut id, mut rate, mut shm, mut control) = (None, None, None, None, None);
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
    rustix::io::fcntl_setfd(&owned, FdFlags::CLOEXEC).ok()?;
    Some(owned)
}

struct Host;
struct HostShared;

impl SharedHandler<'_> for HostShared {
    fn request_restart(&self) {}
    fn request_process(&self) {}
    // Rückrufe auf den Haupt Thread bedient Stufe 2 nicht (offener Punkt in ADR 0023).
    fn request_callback(&self) {}
}

impl HostHandlers for Host {
    type Shared<'a> = HostShared;
    type MainThread<'a> = ();
    type AudioProcessor<'a> = ();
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
    let stop = Arc::new(AtomicBool::new(false));
    let Some(processor) = plugin.processor.take() else {
        return ExitCode::from(2);
    };
    let audio = {
        let (shm, mailbox, stop) = (shm.clone(), mailbox.clone(), stop.clone());
        std::thread::Builder::new()
            .name("plugin-audio".into())
            .spawn(move || {
                let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    audio_loop(processor, &shm, &mailbox, &stop)
                }));
                // Ein Absturz des Audio Threads darf keinen Prozess hinterlassen, der nie mehr
                // antwortet. Die DAW sieht das Ende als Absturz und läuft trocken weiter.
                caught.unwrap_or_else(|_| std::process::abort())
            })
    };
    let Ok(audio) = audio else {
        send(&Reply::Error("Audio Thread nicht startbar".into()));
        return ExitCode::from(2);
    };

    let latency = plugin.latency();
    if !send(&Reply::Ready {
        channels: CHANNELS,
        latency,
    }) {
        // Die DAW ist weg. Ohne Aufräumen enden, der Audio Thread hält noch den Prozessor.
        std::process::exit(0);
    }

    let mut reader = BufReader::new(control);
    while let Ok(Some(line)) = read_line(&mut reader) {
        let ok = match Request::parse(&line) {
            Some(Request::Params) => {
                let mut ok = true;
                for info in plugin.params() {
                    ok &= send(&Reply::Param(info));
                }
                ok && send(&Reply::End)
            }
            Some(Request::Set { id, value }) => {
                if plugin.param_ids.contains(&id) {
                    mailbox
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push((id, value));
                    send(&Reply::Ok)
                } else {
                    send(&Reply::Error(format!("unbekannter Parameter {id}")))
                }
            }
            Some(Request::Latency) => send(&Reply::Latency(plugin.latency())),
            Some(Request::Shutdown) => break,
            None => send(&Reply::Error(format!("unbekannte Anfrage {line:?}"))),
        };
        if !ok {
            break;
        }
    }

    stop.store(true, Ordering::Release);
    let _ = futex::wake(&shm.header().request, futex::Flags::empty(), 1);
    if let Ok(stopped) = audio.join() {
        plugin.instance.deactivate(stopped);
    }
    send(&Reply::Bye);
    // Instanz und Eintrag werden nicht freigegeben: der Prozess endet ohnehin, und ein Plugin,
    // das erst beim Zerstören abstürzt, soll das saubere Ende nicht verderben.
    std::process::exit(0)
}

/// Eine geladene, aktivierte Instanz.
struct Loaded {
    instance: PluginInstance<Host>,
    processor: Option<StoppedPluginAudioProcessor<Host>>,
    params_ext: Option<PluginParams>,
    latency_ext: Option<PluginLatency>,
    param_ids: Vec<u32>,
}

impl Loaded {
    fn latency(&mut self) -> u32 {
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
            let id = info.id.get();
            let value = ext
                .get_value(&handle, info.id)
                .filter(|v| v.is_finite())
                .unwrap_or(info.default_value);
            out.push(ParamInfo {
                id,
                name: String::from_utf8_lossy(info.name).into_owned(),
                min: info.min_value,
                max: info.max_value,
                default: info.default_value,
                value,
            });
        }
        out
    }
}

/// Lädt die Datei, legt die Instanz an, prüft die Audio Ports und aktiviert sie.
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
        "rustdaw",
        "rustdaw",
        "https://github.com/jona1502/rustdaw",
        "0.1.0",
    )
    .map_err(|e| error(e.to_string()))?;
    let mut instance =
        PluginInstance::<Host>::new(|_| HostShared, |_| (), &entry, id.as_c_str(), &host_info)
            .map_err(|e| error(format!("Instanz nicht anlegbar: {e}")))?;
    std::mem::forget(entry);

    let handle = instance.plugin_handle();
    check_audio_ports(&handle)?;
    let params_ext = handle.get_extension::<PluginParams>();
    let latency_ext = handle.get_extension::<PluginLatency>();
    let config = PluginAudioConfiguration {
        sample_rate: args.sample_rate,
        min_frames_count: 1,
        max_frames_count: max_frames,
    };
    let processor = instance
        .activate(|_, _| (), config)
        .map_err(|e| error(format!("Aktivieren fehlgeschlagen: {e}")))?;
    let mut loaded = Loaded {
        instance,
        processor: Some(processor),
        params_ext,
        latency_ext,
        param_ids: Vec::new(),
    };
    loaded.param_ids = loaded.params().iter().map(|p| p.id).collect();
    Ok(loaded)
}

/// Verlangt genau einen Eingang und einen Ausgang mit je zwei Kanälen.
fn check_audio_ports(handle: &PluginMainThreadHandle) -> Result<(), Reply> {
    let unsupported = |text: String| Reply::Unsupported(text);
    let ports = handle
        .get_extension::<PluginAudioPorts>()
        .ok_or_else(|| unsupported("keine Audio Ports".into()))?;
    let mut buffer = AudioPortInfoBuffer::new();
    for (is_input, side) in [(true, "Eingänge"), (false, "Ausgänge")] {
        let count = ports.count(handle, is_input);
        if count != 1 {
            return Err(unsupported(format!(
                "{count} {side}, unterstützt ist genau einer"
            )));
        }
        let info = ports
            .get(handle, 0, is_input, &mut buffer)
            .ok_or_else(|| unsupported(format!("{side} nicht lesbar")))?;
        if info.channel_count != CHANNELS {
            return Err(unsupported(format!(
                "{side} mit {} Kanälen, unterstützt ist nur Stereo",
                info.channel_count
            )));
        }
    }
    Ok(())
}

/// Der Audio Thread: wartet auf Blöcke, verarbeitet sie und meldet sie fertig. Allokiert nur
/// vor der Schleife.
fn audio_loop(
    processor: StoppedPluginAudioProcessor<Host>,
    shm: &SharedBlock,
    mailbox: &Mailbox,
    stop: &AtomicBool,
) -> StoppedPluginAudioProcessor<Host> {
    let header = shm.header();
    let max = shm.layout().max_frames as usize;
    let mut inputs = vec![vec![0.0f32; max]; CHANNELS as usize];
    let mut outputs = vec![vec![0.0f32; max]; CHANNELS as usize];
    let mut in_ports = AudioPorts::with_capacity(CHANNELS as usize, 1);
    let mut out_ports = AudioPorts::with_capacity(CHANNELS as usize, 1);
    let placeholder = ParamValueEvent::new(0, ClapId::new(0), Pckn::match_all(), 0.0);
    let mut events = [placeholder; EVENTS_PER_BLOCK];
    let idle = rustix::thread::futex::Timespec {
        tv_sec: 0,
        tv_nsec: IDLE_WAIT_NS,
    };
    let mut steady: u64 = 0;

    let mut processor = match processor.start_processing() {
        Ok(started) => started,
        Err(e) => return e.into_stopped_processor(),
    };
    // Nicht `request` lesen: die DAW darf den ersten Block schon nach `ready` anfordern, bevor
    // dieser Thread hier ankommt. `done` schreibt nur der Host, das ist der letzte fertige Block.
    let mut seen = header.done.load(Ordering::Acquire);
    while !stop.load(Ordering::Acquire) {
        let request = header.request.load(Ordering::Acquire);
        if request == seen {
            let _ = futex::wait(&header.request, futex::Flags::empty(), seen, Some(&idle));
            continue;
        }
        header.woke_ns.store(now_ns(), Ordering::Relaxed);
        let frames = header.frames.load(Ordering::Relaxed) as usize;
        let result = if frames == 0 || frames > max {
            RESULT_BAD_BLOCK
        } else {
            for (ch, buf) in inputs.iter_mut().enumerate() {
                for (dst, src) in buf[..frames].iter_mut().zip(shm.input(ch as u32)) {
                    *dst = f32::from_bits(src.load(Ordering::Relaxed));
                }
            }
            let mut n = 0;
            if let Ok(mut queue) = mailbox.try_lock() {
                n = queue.len().min(EVENTS_PER_BLOCK);
                for (slot, (id, value)) in events.iter_mut().zip(queue.drain(..n)) {
                    *slot = ParamValueEvent::new(0, ClapId::new(id), Pckn::match_all(), value);
                }
            }
            let pending = &events[..n];
            let input_events = InputEvents::from_buffer(&pending);
            let mut output_events = OutputEvents::void();
            let input_audio = in_ports.with_input_buffers([AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_input_only(
                    inputs
                        .iter_mut()
                        .map(|b| InputChannel::variable(&mut b[..frames])),
                ),
            }]);
            let mut output_audio = out_ports.with_output_buffers([AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_output_only(
                    outputs.iter_mut().map(|b| &mut b[..frames]),
                ),
            }]);
            let status = processor.process(
                &input_audio,
                &mut output_audio,
                &input_events,
                &mut output_events,
                Some(steady),
                None,
            );
            steady = steady.wrapping_add(frames as u64);
            if status.is_ok() {
                for (ch, buf) in outputs.iter().enumerate() {
                    for (dst, src) in shm.output(ch as u32).iter().zip(&buf[..frames]) {
                        dst.store(src.to_bits(), Ordering::Relaxed);
                    }
                }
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!((got.shm_fd, got.control_fd), (5, 6));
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
