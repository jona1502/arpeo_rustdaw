//! Was das Plugin vom Host verlangen darf: die Rückrufe der CLAP Host Erweiterungen im Plugin
//! Prozess.
//!
//! Rückrufe kommen teils aus beliebigen Threads. Sie setzen deshalb nur atomare Merker in
//! [`Signals`] und wecken den Haupt Thread über ein `eventfd`, der sie in seiner Schleife
//! abarbeitet (`plugin_host`). Zeitgeber und Deskriptoren des Plugins ([`Watches`]) gehören dem
//! Haupt Thread allein.

use std::cell::{Cell, RefCell};
use std::ffi::CStr;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd, RawFd};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use clack_extensions::audio_ports::{AudioPortRescanFlags, HostAudioPorts, HostAudioPortsImpl};
use clack_extensions::gui::{GuiSize, HostGui, HostGuiImpl};
use clack_extensions::latency::{HostLatency, HostLatencyImpl};
use clack_extensions::log::{HostLog, HostLogImpl, LogSeverity};
use clack_extensions::note_ports::{
    HostNotePorts, HostNotePortsImpl, NoteDialects, NotePortRescanFlags,
};
use clack_extensions::params::{
    HostParams, HostParamsImplMainThread, HostParamsImplShared, ParamClearFlags, ParamRescanFlags,
};
use clack_extensions::posix_fd::{FdFlags, HostPosixFd, HostPosixFdImpl};
use clack_extensions::preset_discovery::preset_data::Location;
use clack_extensions::preset_discovery::{HostPresetLoad, HostPresetLoadImpl};
use clack_extensions::state::{HostState, HostStateImpl};
use clack_extensions::tail::{HostTail, HostTailImpl};
use clack_extensions::thread_check::{HostThreadCheck, HostThreadCheckImpl};
use clack_extensions::timer::{HostTimer, HostTimerImpl, TimerId};
use clack_host::prelude::*;
use rustix::event::EventfdFlags;

/// Kürzeste Periode eines Zeitgebers. Manche Plugins verlangen 0 oder 1 ms, das ließe den Haupt
/// Thread durchlaufen.
const MIN_TIMER: Duration = Duration::from_millis(8);
/// So viele Zeitgeber und Deskriptoren darf ein Plugin höchstens anmelden.
const MAX_WATCHES: usize = 256;

thread_local! {
    static IS_AUDIO: Cell<bool> = const { Cell::new(false) };
}

/// Markiert den aufrufenden Thread als Audio Thread, für `clap.thread-check`.
pub fn mark_audio_thread() {
    IS_AUDIO.with(|a| a.set(true));
}

/// Merker vom Plugin an den Haupt Thread, aus jedem Thread setzbar.
pub struct Signals {
    wake: OwnedFd,
    main: ThreadId,
    /// `request_callback`.
    pub callback: AtomicBool,
    /// `request_restart`: das Plugin will neu aktiviert werden, etwa für eine neue Latenz.
    pub restart: AtomicBool,
    /// `request_flush`: Parameter ohne Audio abholen.
    pub flush: AtomicBool,
    /// Der Audio Thread hat Parameter geholt und übergibt sie gerade.
    pub applying: AtomicBool,
    /// Der Zustand hat sich geändert.
    pub changed: AtomicBool,
    /// Das Plugin hat sein Fenster selbst geschlossen.
    pub gui_closed: AtomicBool,
    /// Gewünschte Fenstergröße, gepackt, 0 für keine.
    gui_size: AtomicU64,
}

impl Signals {
    /// Neue Merker, der aufrufende Thread ist der Haupt Thread.
    pub fn new() -> Result<Arc<Self>, String> {
        let wake = rustix::event::eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)
            .map_err(|e| format!("eventfd: {e}"))?;
        Ok(Arc::new(Self {
            wake,
            main: std::thread::current().id(),
            callback: AtomicBool::new(false),
            restart: AtomicBool::new(false),
            flush: AtomicBool::new(false),
            applying: AtomicBool::new(false),
            changed: AtomicBool::new(false),
            gui_closed: AtomicBool::new(false),
            gui_size: AtomicU64::new(0),
        }))
    }

    /// Setzt einen Merker und weckt den Haupt Thread.
    pub(crate) fn raise(&self, flag: &AtomicBool) {
        flag.store(true, Ordering::Release);
        self.notify();
    }

    /// Weckt den Haupt Thread. Blockiert nie, ein voller Zähler weckt ohnehin schon.
    pub fn notify(&self) {
        let _ = rustix::io::write(&self.wake, &1u64.to_ne_bytes());
    }

    /// Deskriptor, der lesbar wird, wenn etwas zu tun ist.
    pub fn wake_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }

    /// Setzt den Wecker zurück. Vor dem Lesen der Merker aufrufen.
    pub fn drain(&self) {
        let mut buf = [0u8; 8];
        let _ = rustix::io::read(&self.wake, &mut buf);
    }

    /// Ob der Aufrufer der Haupt Thread ist.
    pub fn on_main_thread(&self) -> bool {
        std::thread::current().id() == self.main
    }

    /// Das Plugin wünscht sich diese Größe für sein Fenster.
    pub fn wish_size(&self, size: GuiSize) {
        self.gui_size.store(size.pack_to_u64(), Ordering::Release);
        self.notify();
    }

    /// Nimmt die gewünschte Fenstergröße.
    pub fn take_gui_size(&self) -> Option<GuiSize> {
        match self.gui_size.swap(0, Ordering::AcqRel) {
            0 => None,
            raw => Some(GuiSize::unpack_from_u64(raw)),
        }
    }
}

/// Ein angemeldeter Zeitgeber.
struct Timer {
    id: u32,
    period: Duration,
    next: Instant,
}

/// Zeitgeber und Deskriptoren des Plugins, nur im Haupt Thread.
#[derive(Default)]
pub struct Watches {
    timers: RefCell<Vec<Timer>>,
    fds: RefCell<Vec<(RawFd, FdFlags)>>,
    next_id: Cell<u32>,
}

impl Watches {
    /// Wie lange die Schleife bis zum nächsten Zeitgeber schlafen darf.
    pub fn until_next(&self, now: Instant) -> Option<Duration> {
        self.timers
            .borrow()
            .iter()
            .map(|t| t.next.saturating_duration_since(now))
            .min()
    }

    /// Meldet einen Zeitgeber an, `None`, wenn es zu viele sind.
    pub fn add_timer(&self, period: Duration) -> Option<TimerId> {
        let mut timers = self.timers.borrow_mut();
        if timers.len() >= MAX_WATCHES {
            return None;
        }
        let id = self.next_id.get();
        self.next_id.set(id.wrapping_add(1));
        let period = period.max(MIN_TIMER);
        timers.push(Timer {
            id,
            period,
            next: Instant::now() + period,
        });
        Some(TimerId(id))
    }

    /// Meldet einen Zeitgeber ab.
    pub fn remove_timer(&self, id: TimerId) {
        self.timers.borrow_mut().retain(|t| t.id != id.0);
    }

    /// Meldet einen Deskriptor an. `false`, wenn er ungültig oder schon da ist oder es zu viele
    /// sind.
    pub fn add_fd(&self, fd: RawFd, flags: FdFlags) -> bool {
        let mut fds = self.fds.borrow_mut();
        if fd < 0 || fds.len() >= MAX_WATCHES || fds.iter().any(|(f, _)| *f == fd) {
            return false;
        }
        fds.push((fd, flags));
        true
    }

    /// Meldet alle Zeitgeber ab.
    pub fn clear_timers(&self) {
        self.timers.borrow_mut().clear();
    }

    /// Fällige Zeitgeber, ihr nächster Termin zählt ab jetzt.
    pub fn due(&self, now: Instant) -> Vec<TimerId> {
        let mut timers = self.timers.borrow_mut();
        let due = timers.iter_mut().filter(|t| t.next <= now);
        due.map(|t| {
            t.next = now + t.period;
            TimerId(t.id)
        })
        .collect()
    }

    /// Ob der Zeitgeber noch angemeldet ist. Ein Rückruf darf andere abmelden.
    pub fn has_timer(&self, id: TimerId) -> bool {
        self.timers.borrow().iter().any(|t| t.id == id.0)
    }

    /// Kopie der angemeldeten Deskriptoren.
    pub fn fds(&self) -> Vec<(RawFd, FdFlags)> {
        self.fds.borrow().clone()
    }

    /// Ob der Deskriptor noch angemeldet ist.
    pub fn has_fd(&self, fd: RawFd) -> bool {
        self.fds.borrow().iter().any(|(f, _)| *f == fd)
    }

    /// Vergisst einen Deskriptor, den das Plugin geschlossen hat, ohne ihn abzumelden.
    pub fn forget_fd(&self, fd: RawFd) {
        self.fds.borrow_mut().retain(|(f, _)| *f != fd);
    }
}

/// Die Host Typen für clack.
pub struct Host;

/// Rückrufe aus beliebigen Threads.
pub struct HostShared(pub Arc<Signals>);

/// Rückrufe im Haupt Thread.
pub struct HostMain {
    /// Merker, geteilt mit den anderen Threads.
    pub signals: Arc<Signals>,
    /// Zeitgeber und Deskriptoren, geteilt mit der Schleife.
    pub watches: Rc<Watches>,
}

/// Rückrufe im Audio Thread.
pub struct HostAudio;

impl HostHandlers for Host {
    type Shared<'a> = HostShared;
    type MainThread<'a> = HostMain;
    type AudioProcessor<'a> = HostAudio;

    fn declare_extensions(builder: &mut HostExtensions<Self>, _shared: &HostShared) {
        builder
            .register::<HostAudioPorts>()
            .register::<HostGui>()
            .register::<HostLatency>()
            .register::<HostLog>()
            .register::<HostNotePorts>()
            .register::<HostParams>()
            .register::<HostPosixFd>()
            .register::<HostPresetLoad>()
            .register::<HostState>()
            .register::<HostTail>()
            .register::<HostThreadCheck>()
            .register::<HostTimer>();
    }
}

impl SharedHandler<'_> for HostShared {
    fn request_restart(&self) {
        self.0.raise(&self.0.restart);
    }
    // Der Audio Thread verarbeitet jeden Block, den die DAW schickt, ein Schlaf gibt es nicht.
    fn request_process(&self) {}
    fn request_callback(&self) {
        self.0.raise(&self.0.callback);
    }
}

impl HostGuiImpl for HostShared {
    fn resize_hints_changed(&self) {}

    fn request_resize(&self, new_size: GuiSize) -> Result<(), HostError> {
        self.0.wish_size(new_size);
        Ok(())
    }

    fn request_show(&self) -> Result<(), HostError> {
        Ok(())
    }

    fn request_hide(&self) -> Result<(), HostError> {
        self.0.raise(&self.0.gui_closed);
        Ok(())
    }

    fn closed(&self, _was_destroyed: bool) {
        self.0.raise(&self.0.gui_closed);
    }
}

impl HostLogImpl for HostShared {
    fn log(&self, severity: LogSeverity, message: &str) {
        let quiet = matches!(severity, LogSeverity::Debug | LogSeverity::Info);
        if !quiet {
            eprintln!("Plugin: {severity}: {message}");
        }
    }
}

impl HostParamsImplShared for HostShared {
    fn request_flush(&self) {
        self.0.raise(&self.0.flush);
    }
}

impl HostThreadCheckImpl for HostShared {
    fn is_main_thread(&self) -> bool {
        self.0.on_main_thread()
    }
    fn is_audio_thread(&self) -> bool {
        IS_AUDIO.with(Cell::get)
    }
}

impl MainThreadHandler<'_> for HostMain {}

impl HostAudioPortsImpl for HostMain {
    fn is_rescan_flag_supported(&self, _flag: AudioPortRescanFlags) -> bool {
        false
    }
    fn rescan(&self, _flags: AudioPortRescanFlags) {}
}

impl HostLatencyImpl for HostMain {
    // Die DAW fragt den Stand laufend ab, die Schleife muss nur wach werden.
    fn changed(&self) {
        self.signals.notify();
    }
}

impl HostNotePortsImpl for HostMain {
    fn supported_dialects(&self) -> NoteDialects {
        NoteDialects::CLAP | NoteDialects::MIDI
    }
    fn rescan(&self, _flags: NotePortRescanFlags) {}
}

impl HostParamsImplMainThread for HostMain {
    fn rescan(&self, flags: ParamRescanFlags) {
        if flags.contains(ParamRescanFlags::VALUES) {
            self.signals.changed.store(true, Ordering::Release);
        }
    }
    fn clear(&self, _param_id: ClapId, _flags: ParamClearFlags) {}
}

impl HostStateImpl for HostMain {
    fn mark_dirty(&self) {
        self.signals.changed.store(true, Ordering::Release);
    }
}

impl HostPresetLoadImpl for HostMain {
    fn on_error(&self, _at: Location, _key: Option<&CStr>, code: i32, message: Option<&CStr>) {
        let message = message.map(CStr::to_string_lossy).unwrap_or_default();
        eprintln!("Plugin: Preset nicht geladen ({code}): {message}");
    }

    fn loaded(&self, _at: Location, _key: Option<&CStr>) {
        self.signals.changed.store(true, Ordering::Release);
    }
}

impl HostTimerImpl for HostMain {
    fn register_timer(&self, period_ms: u32) -> Result<TimerId, HostError> {
        self.watches
            .add_timer(Duration::from_millis(u64::from(period_ms)))
            .ok_or(HostError::Message("zu viele Zeitgeber"))
    }

    fn unregister_timer(&self, timer_id: TimerId) -> Result<(), HostError> {
        let mut timers = self.watches.timers.borrow_mut();
        let before = timers.len();
        timers.retain(|t| t.id != timer_id.0);
        if timers.len() == before {
            return Err(HostError::Message("unbekannter Zeitgeber"));
        }
        Ok(())
    }
}

impl HostPosixFdImpl for HostMain {
    fn register_fd(&self, fd: RawFd, flags: FdFlags) -> Result<(), HostError> {
        if !self.watches.add_fd(fd, flags) {
            return Err(HostError::Message("Deskriptor nicht anmeldbar"));
        }
        Ok(())
    }

    fn modify_fd(&self, fd: RawFd, flags: FdFlags) -> Result<(), HostError> {
        let mut fds = self.watches.fds.borrow_mut();
        let entry = fds.iter_mut().find(|(f, _)| *f == fd);
        entry
            .map(|e| e.1 = flags)
            .ok_or(HostError::Message("unbekannter Deskriptor"))
    }

    fn unregister_fd(&self, fd: RawFd) -> Result<(), HostError> {
        if !self.watches.has_fd(fd) {
            return Err(HostError::Message("unbekannter Deskriptor"));
        }
        self.watches.forget_fd(fd);
        Ok(())
    }
}

impl AudioProcessorHandler<'_> for HostAudio {}

impl HostTailImpl for HostAudio {
    fn changed(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn main_side() -> HostMain {
        HostMain {
            signals: Signals::new().unwrap(),
            watches: Rc::default(),
        }
    }

    #[test]
    fn timers_fire_after_their_period_and_can_be_removed() {
        let host = main_side();
        let start = Instant::now();
        let fast = host.register_timer(0).unwrap();
        let slow = host.register_timer(10_000).unwrap();
        assert!(host.watches.due(start).is_empty());
        assert!(host.watches.until_next(start).unwrap() <= Duration::from_secs(1));
        let later = start + Duration::from_secs(1);
        assert_eq!(host.watches.due(later), vec![fast]);
        assert!(host.watches.due(later).is_empty(), "erst nach der Periode");
        host.unregister_timer(fast).unwrap();
        assert!(host.unregister_timer(fast).is_err());
        assert!(!host.watches.has_timer(fast) && host.watches.has_timer(slow));
    }

    #[test]
    fn descriptors_are_registered_once() {
        let host = main_side();
        host.register_fd(9, FdFlags::READ).unwrap();
        assert!(host.register_fd(9, FdFlags::READ).is_err());
        host.modify_fd(9, FdFlags::WRITE).unwrap();
        assert_eq!(host.watches.fds(), vec![(9, FdFlags::WRITE)]);
        host.unregister_fd(9).unwrap();
        assert!(host.modify_fd(9, FdFlags::READ).is_err());
    }

    #[test]
    fn a_wish_is_taken_once() {
        let signals = Signals::new().unwrap();
        let shared = HostShared(signals.clone());
        let size = GuiSize {
            width: 640,
            height: 480,
        };
        shared.request_resize(size).unwrap();
        assert_eq!(signals.take_gui_size(), Some(size));
        assert_eq!(signals.take_gui_size(), None);
        shared.request_callback();
        assert!(signals.callback.swap(false, Ordering::AcqRel));
        assert!(shared.is_main_thread() && !shared.is_audio_thread());
    }
}
