//! Was ein VST3 Plugin vom Host erwartet, als Objekte nach dem Muster von COM: Nachrichten,
//! Ströme, Parameter und Noten eines Blocks, Rückrufe der Bedienung und die Schleife für Fenster.
//!
//! Jedes Objekt gehört dem Host Prozess. Das Plugin darf Referenzen behalten, darum zählt jedes
//! seine eigenen. Rückrufe können aus fremden Threads kommen, was sie anfassen ist deshalb
//! entweder atomar, hinter einer Sperre oder auf den Haupt Thread beschränkt (geprüft).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int, c_void};
use std::os::fd::RawFd;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use ::vst3::Steinberg::Linux::{
    IEventHandler, IEventHandlerTrait, IRunLoop, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait,
};
use ::vst3::Steinberg::Vst::{
    Event, IAttributeList, IAttributeListTrait, IComponentHandler, IComponentHandler2,
    IComponentHandler2Trait, IComponentHandlerTrait, IEventList, IEventListTrait, IHostApplication,
    IHostApplicationTrait, IMessage, IMessageTrait, IParamValueQueue, IParamValueQueueTrait,
    IParameterChanges, IParameterChangesTrait, RestartFlags_, String128,
};
use ::vst3::Steinberg::{
    IBStream, IBStream_::IStreamSeekMode_, IBStreamTrait, IPlugFrame, IPlugFrameTrait, IPlugView,
    IPlugViewTrait, TBool, TUID, ViewRect, kInvalidArgument, kNotImplemented, kResultFalse,
    kResultOk, tresult,
};
use ::vst3::{Class, ComPtr, ComRef, ComWrapper, Interface};
use clack_extensions::gui::GuiSize;
use clack_extensions::posix_fd::FdFlags;
use clack_extensions::timer::TimerId;

use crate::control::MAX_STATE;
use crate::host_callbacks::{Signals, Watches};
use crate::plugin_host::Mailbox;
use crate::vst3::owned;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Schreibt einen Text mit NUL in ein Feld fester Länge.
fn put_wide(text: &str, out: &mut [u16]) {
    let Some((last, room)) = out.split_last_mut() else {
        return;
    };
    *last = 0;
    room.fill(0);
    for (dst, src) in room.iter_mut().zip(text.encode_utf16()) {
        *dst = src;
    }
}

/// Ein Parameter, wie ihn Bedienung und Prozessor zuletzt kannten.
pub(crate) struct Param {
    pub(crate) id: u32,
    /// Größter Wert für die DAW: Zahl der Stufen, sonst 1. VST3 selbst rechnet von 0 bis 1.
    pub(crate) max: f64,
    pub(crate) read_only: bool,
    /// Stand des Prozessors von 0 bis 1, als Bits.
    known: AtomicU64,
    /// Die Bedienung kennt `known` noch nicht.
    stale: AtomicBool,
    /// Der Nutzer hält den Regler im Fenster gerade fest.
    held: AtomicBool,
}

/// Der Abgleich der Parameter: VST3 trennt Bedienung und Prozessor, der Host trägt jeden Wert zur
/// anderen Seite.
pub(crate) struct Params {
    /// Nach Kennung sortiert.
    list: Vec<Param>,
    stale: AtomicBool,
}

impl Params {
    /// Aus Kennung, größtem Wert, Schreibschutz und aktuellem Stand.
    pub(crate) fn new(list: impl Iterator<Item = (u32, f64, bool, f64)>) -> Self {
        let mut list: Vec<Param> = list
            .map(|(id, max, read_only, value)| Param {
                id,
                max,
                read_only,
                known: AtomicU64::new(value.to_bits()),
                stale: AtomicBool::new(false),
                held: AtomicBool::new(false),
            })
            .collect();
        list.sort_by_key(|p| p.id);
        list.dedup_by_key(|p| p.id);
        Self {
            list,
            stale: AtomicBool::new(false),
        }
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Param> {
        self.list.iter()
    }

    pub(crate) fn get(&self, id: u32) -> Option<&Param> {
        let at = self.list.binary_search_by_key(&id, |p| p.id).ok()?;
        self.list.get(at)
    }

    /// Der Prozessor hat diesen Wert, die Bedienung bekommt ihn beim nächsten Abgleich.
    pub(crate) fn processed(&self, param: &Param, value: f64) {
        param.known.store(value.to_bits(), Ordering::Relaxed);
        param.stale.store(true, Ordering::Release);
        self.stale.store(true, Ordering::Release);
    }

    /// Reicht der Bedienung alles nach, was sie noch nicht kennt.
    pub(crate) fn sync(&self, mut each: impl FnMut(u32, f64)) {
        if !self.stale.swap(false, Ordering::AcqRel) {
            return;
        }
        for param in &self.list {
            if param.held.load(Ordering::Acquire) {
                // Kommt nach dem Loslassen dran.
                if param.stale.load(Ordering::Acquire) {
                    self.stale.store(true, Ordering::Release);
                }
            } else if param.stale.swap(false, Ordering::AcqRel) {
                each(param.id, param.known());
            }
        }
    }

    /// Mit dem Fenster ist auch jeder Griff daran weg.
    pub(crate) fn release_all(&self) {
        for param in &self.list {
            param.held.store(false, Ordering::Release);
        }
    }
}

impl Param {
    pub(crate) fn known(&self) -> f64 {
        f64::from_bits(self.known.load(Ordering::Relaxed))
    }

    /// Die Bedienung ist auf dem Stand des Prozessors, ihr eigener Wert zählt also.
    pub(crate) fn settled(&self) -> bool {
        !self.stale.load(Ordering::Acquire) && !self.held.load(Ordering::Acquire)
    }

    /// Beide Seiten haben diesen Wert.
    pub(crate) fn settle(&self, value: f64) {
        self.known.store(value.to_bits(), Ordering::Relaxed);
        self.stale.store(false, Ordering::Release);
    }
}

/// Rückrufe der Bedienung.
pub(crate) struct Handler {
    pub(crate) signals: Arc<Signals>,
    pub(crate) params: OnceLock<Arc<Params>>,
    /// Steht erst, wenn das Plugin läuft.
    pub(crate) mailbox: OnceLock<Arc<Mailbox>>,
    /// Die Bedienung hat Werte geändert, ohne sie zu nennen.
    pub(crate) reread: AtomicBool,
    /// Latenz oder Anschlüsse sind neu, das Plugin muss neu aktiviert werden.
    pub(crate) reactivate: AtomicBool,
    /// Die Regler der Tastatur hängen an anderen Parametern.
    pub(crate) remap: AtomicBool,
}

impl Class for Handler {
    type Interfaces = (IComponentHandler, IComponentHandler2);
}

impl Handler {
    fn param(&self, id: u32) -> Option<&Param> {
        self.params.get()?.get(id)
    }

    fn hold(&self, id: u32, held: bool) -> tresult {
        match self.param(id) {
            Some(param) => {
                param.held.store(held, Ordering::Release);
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
}

impl IComponentHandlerTrait for Handler {
    unsafe fn beginEdit(&self, id: u32) -> tresult {
        self.hold(id, true)
    }

    unsafe fn performEdit(&self, id: u32, value: f64) -> tresult {
        let (Some(param), Some(mailbox)) = (self.param(id), self.mailbox.get()) else {
            return kInvalidArgument;
        };
        if !value.is_finite() {
            return kInvalidArgument;
        }
        let value = value.clamp(0.0, 1.0);
        param.settle(value);
        crate::plugin_host::set(mailbox, id, value * param.max);
        self.signals.changed.store(true, Ordering::Release);
        kResultOk
    }

    unsafe fn endEdit(&self, id: u32) -> tresult {
        self.hold(id, false)
    }

    unsafe fn restartComponent(&self, flags: i32) -> tresult {
        use RestartFlags_::*;
        if flags & kParamValuesChanged != 0 {
            self.signals.changed.store(true, Ordering::Release);
            self.signals.raise(&self.reread);
        }
        if flags & kMidiCCAssignmentChanged != 0 {
            self.signals.raise(&self.remap);
        }
        if flags & (kLatencyChanged | kIoChanged | kReloadComponent) != 0 {
            self.signals.raise(&self.reactivate);
        }
        kResultOk
    }
}

impl IComponentHandler2Trait for Handler {
    unsafe fn setDirty(&self, state: TBool) -> tresult {
        if state != 0 {
            self.signals.changed.store(true, Ordering::Release);
        }
        kResultOk
    }
    unsafe fn requestOpenEditor(&self, _name: *const c_char) -> tresult {
        kNotImplemented
    }
    unsafe fn startGroupEdit(&self) -> tresult {
        kResultOk
    }
    unsafe fn finishGroupEdit(&self) -> tresult {
        kResultOk
    }
}

/// Der Host selbst: legt Nachrichten an, führt Zeitgeber und Deskriptoren und nimmt Wünsche des
/// Fensters entgegen. Lebt nur im Haupt Thread, bis auf [`IHostApplication`].
pub(crate) struct Context {
    pub(crate) signals: Arc<Signals>,
    pub(crate) watches: Rc<Watches>,
    timers: RefCell<Vec<(TimerId, ComPtr<ITimerHandler>)>>,
    fds: RefCell<Vec<(RawFd, ComPtr<IEventHandler>)>>,
    /// Größe, die das Fenster des Plugins schon kennt.
    pub(crate) size: Cell<Option<(u32, u32)>>,
}

impl Class for Context {
    type Interfaces = (IHostApplication, IPlugFrame, IRunLoop);
}

impl Context {
    pub(crate) fn new(signals: Arc<Signals>, watches: Rc<Watches>) -> Self {
        Self {
            signals,
            watches,
            timers: RefCell::default(),
            fds: RefCell::default(),
            size: Cell::new(None),
        }
    }

    /// Ruft den Besitzer eines fälligen Zeitgebers.
    pub(crate) fn tick(&self, id: TimerId) {
        // Erst kopieren: der Rückruf darf Zeitgeber an und abmelden.
        let timers = self.timers.borrow();
        let handler = timers.iter().find(|t| t.0 == id).map(|t| t.1.clone());
        drop(timers);
        if let Some(handler) = handler {
            // SAFETY: Das Objekt des Plugins lebt, solange diese Referenz besteht. Haupt Thread.
            unsafe { handler.onTimer() };
        }
    }

    /// Ruft den Besitzer eines bereiten Deskriptors.
    pub(crate) fn ready(&self, fd: RawFd) {
        let fds = self.fds.borrow();
        let handler = fds.iter().find(|f| f.0 == fd).map(|f| f.1.clone());
        drop(fds);
        if let Some(handler) = handler {
            // SAFETY: Wie bei `tick`.
            unsafe { handler.onFDIsSet(fd) };
        }
    }
}

impl IHostApplicationTrait for Context {
    unsafe fn getName(&self, name: *mut String128) -> tresult {
        // SAFETY: Das Plugin übergibt ein Feld dieser Größe oder null.
        match unsafe { name.as_mut() } {
            Some(name) => {
                put_wide("Arpeo", name);
                kResultOk
            }
            None => kInvalidArgument,
        }
    }

    unsafe fn createInstance(
        &self,
        cid: *mut TUID,
        _iid: *mut TUID,
        obj: *mut *mut c_void,
    ) -> tresult {
        if cid.is_null() || obj.is_null() {
            return kInvalidArgument;
        }
        // SAFETY: Nicht null, das Plugin übergibt Kennung und Platz für das Ergebnis. Es bekommt
        // die Referenz.
        unsafe {
            let cid = (*cid).map(|b| b as u8);
            *obj = if cid == IMessage::IID {
                give::<_, IMessage>(Message::default())
            } else if cid == IAttributeList::IID {
                give::<_, IAttributeList>(Attributes::default())
            } else {
                std::ptr::null_mut()
            };
            if (*obj).is_null() {
                kResultFalse
            } else {
                kResultOk
            }
        }
    }
}

/// Ein neues Objekt, dessen einzige Referenz der Empfänger bekommt.
fn give<C, I: Interface>(object: C) -> *mut c_void
where
    C: Class + 'static,
    C::Interfaces: ::vst3::com_scrape_types::MakeHeader<C, ComWrapper<C>>,
{
    let pointer = ComWrapper::new(object).to_com_ptr::<I>();
    pointer.map_or(std::ptr::null_mut(), |p| p.into_raw().cast())
}

impl IPlugFrameTrait for Context {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        // SAFETY: Das Plugin übergibt sein lebendes Fenster und eine Größe, oder null.
        let (Some(view), Some(rect)) =
            (unsafe { ComRef::from_raw(view) }, unsafe { size.as_ref() })
        else {
            return kInvalidArgument;
        };
        let Some(size) = rect_size(rect).filter(|_| self.signals.on_main_thread()) else {
            return kInvalidArgument;
        };
        self.size.set(Some((size.width, size.height)));
        self.signals.wish_size(size);
        let mut rect = *rect;
        // SAFETY: Haupt Thread, die Größe lebt während des Aufrufs. Der Host muss die neue Größe
        // bestätigen.
        unsafe { view.onSize(&mut rect) };
        kResultOk
    }
}

/// Die Größe eines Rechtecks, `None` wenn sie unsinnig ist.
pub(crate) fn rect_size(rect: &ViewRect) -> Option<GuiSize> {
    let side = |from: i32, to: i32| {
        let side = u32::try_from(to.checked_sub(from)?).ok()?;
        (1..=16_384).contains(&side).then_some(side)
    };
    Some(GuiSize {
        width: side(rect.left, rect.right)?,
        height: side(rect.top, rect.bottom)?,
    })
}

impl IRunLoopTrait for Context {
    unsafe fn registerEventHandler(&self, handler: *mut IEventHandler, fd: c_int) -> tresult {
        if !self.signals.on_main_thread() {
            return kResultFalse;
        }
        // SAFETY: Das Plugin übergibt ein lebendes Objekt oder null, die Kopie zählt eine eigene
        // Referenz.
        let Some(handler) = (unsafe { ComRef::from_raw(handler) }) else {
            return kInvalidArgument;
        };
        if !self.watches.add_fd(fd, FdFlags::READ) {
            return kResultFalse;
        }
        self.fds.borrow_mut().push((fd, handler.to_com_ptr()));
        kResultOk
    }

    unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
        if !self.signals.on_main_thread() {
            return kResultFalse;
        }
        let gone = take(&self.fds, |h| h.as_ptr() == handler);
        for (fd, _) in &gone {
            self.watches.forget_fd(*fd);
        }
        if gone.is_empty() {
            kResultFalse
        } else {
            kResultOk
        }
    }

    unsafe fn registerTimer(&self, handler: *mut ITimerHandler, period: u64) -> tresult {
        if !self.signals.on_main_thread() {
            return kResultFalse;
        }
        // SAFETY: Wie bei `registerEventHandler`.
        let Some(handler) = (unsafe { ComRef::from_raw(handler) }) else {
            return kInvalidArgument;
        };
        // Länger als eine Stunde wartet kein Fenster, und die Uhr soll nicht überlaufen.
        let period = Duration::from_millis(period.min(3_600_000));
        let Some(id) = self.watches.add_timer(period) else {
            return kResultFalse;
        };
        self.timers.borrow_mut().push((id, handler.to_com_ptr()));
        kResultOk
    }

    unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
        if !self.signals.on_main_thread() {
            return kResultFalse;
        }
        let gone = take(&self.timers, |h| h.as_ptr() == handler);
        for (id, _) in &gone {
            self.watches.remove_timer(*id);
        }
        if gone.is_empty() {
            kResultFalse
        } else {
            kResultOk
        }
    }
}

/// Nimmt alle Einträge eines Besitzers heraus. Freigegeben werden sie erst beim Aufrufer, wenn die
/// Liste nicht mehr geliehen ist: das kann das Objekt des Plugins zerstören.
fn take<K, I: Interface>(
    list: &RefCell<Vec<(K, ComPtr<I>)>>,
    mine: impl Fn(&ComPtr<I>) -> bool,
) -> Vec<(K, ComPtr<I>)> {
    let mut list = list.borrow_mut();
    let (gone, kept) = std::mem::take(&mut *list)
        .into_iter()
        .partition(|(_, h)| mine(h));
    *list = kept;
    gone
}

/// Eine Nachricht zwischen Bedienung und Prozessor.
pub(crate) struct Message {
    id: Mutex<CString>,
    attributes: ComWrapper<Attributes>,
}

impl Default for Message {
    fn default() -> Self {
        Self {
            id: Mutex::default(),
            attributes: ComWrapper::new(Attributes::default()),
        }
    }
}

impl Class for Message {
    type Interfaces = (IMessage,);
}

impl IMessageTrait for Message {
    unsafe fn getMessageID(&self) -> *const c_char {
        lock(&self.id).as_ptr()
    }
    unsafe fn setMessageID(&self, id: *const c_char) {
        // SAFETY: Das Plugin übergibt einen Text oder null.
        *lock(&self.id) = unsafe { owned(id) };
    }
    unsafe fn getAttributes(&self) -> *mut IAttributeList {
        // Geliehen, die Nachricht hält das Objekt.
        let list = self.attributes.as_com_ref::<IAttributeList>();
        list.map_or(std::ptr::null_mut(), |l| l.as_ptr())
    }
}

enum Value {
    Int(i64),
    Float(f64),
    Text(Vec<u16>),
    Bytes(Box<[u8]>),
}

/// Benannte Werte einer Nachricht.
#[derive(Default)]
pub(crate) struct Attributes(Mutex<HashMap<CString, Value>>);

impl Class for Attributes {
    type Interfaces = (IAttributeList,);
}

impl Attributes {
    /// # Safety
    ///
    /// `id` ist null oder ein Text mit NUL.
    unsafe fn put(&self, id: *const c_char, value: Value) -> tresult {
        // SAFETY: Vertrag der Funktion.
        lock(&self.0).insert(unsafe { owned(id) }, value);
        kResultOk
    }

    /// # Safety
    ///
    /// `id` ist null oder ein Text mit NUL.
    unsafe fn read(&self, id: *const c_char, read: impl FnOnce(&Value) -> bool) -> tresult {
        // SAFETY: Vertrag der Funktion.
        let id = unsafe { owned(id) };
        if lock(&self.0).get(&id).is_some_and(read) {
            kResultOk
        } else {
            kResultFalse
        }
    }
}

// SAFETY (alle Methoden): Das Plugin übergibt nach VST3 Texte mit NUL und Zeiger auf Platz der
// genannten Größe. Null wird abgefangen.
impl IAttributeListTrait for Attributes {
    unsafe fn setInt(&self, id: *const c_char, value: i64) -> tresult {
        // SAFETY: Siehe oben.
        unsafe { self.put(id, Value::Int(value)) }
    }

    unsafe fn getInt(&self, id: *const c_char, out: *mut i64) -> tresult {
        // SAFETY: Siehe oben.
        unsafe {
            self.read(id, |v| match (v, out.as_mut()) {
                (Value::Int(v), Some(out)) => {
                    *out = *v;
                    true
                }
                _ => false,
            })
        }
    }

    unsafe fn setFloat(&self, id: *const c_char, value: f64) -> tresult {
        // SAFETY: Siehe oben.
        unsafe { self.put(id, Value::Float(value)) }
    }

    unsafe fn getFloat(&self, id: *const c_char, out: *mut f64) -> tresult {
        // SAFETY: Siehe oben.
        unsafe {
            self.read(id, |v| match (v, out.as_mut()) {
                (Value::Float(v), Some(out)) => {
                    *out = *v;
                    true
                }
                _ => false,
            })
        }
    }

    unsafe fn setString(&self, id: *const c_char, string: *const u16) -> tresult {
        if string.is_null() {
            return kInvalidArgument;
        }
        let mut text = Vec::new();
        // SAFETY: Siehe oben, der Text endet mit NUL.
        unsafe {
            while *string.add(text.len()) != 0 {
                text.push(*string.add(text.len()));
            }
            self.put(id, Value::Text(text))
        }
    }

    unsafe fn getString(&self, id: *const c_char, out: *mut u16, bytes: u32) -> tresult {
        let room = bytes as usize / 2;
        if out.is_null() || room == 0 {
            return kInvalidArgument;
        }
        // SAFETY: Siehe oben, `out` fasst `room` Zeichen, geschrieben werden höchstens so viele
        // samt NUL.
        unsafe {
            self.read(id, |v| {
                let Value::Text(text) = v else {
                    return false;
                };
                let len = text.len().min(room - 1);
                std::ptr::copy_nonoverlapping(text.as_ptr(), out, len);
                *out.add(len) = 0;
                true
            })
        }
    }

    unsafe fn setBinary(&self, id: *const c_char, data: *const c_void, size: u32) -> tresult {
        if data.is_null() && size > 0 {
            return kInvalidArgument;
        }
        let bytes = match size {
            0 => Box::default(),
            // SAFETY: Siehe oben, nicht null.
            _ => unsafe { std::slice::from_raw_parts(data.cast::<u8>(), size as usize) }.into(),
        };
        // SAFETY: Siehe oben.
        unsafe { self.put(id, Value::Bytes(bytes)) }
    }

    unsafe fn getBinary(
        &self,
        id: *const c_char,
        data: *mut *const c_void,
        size: *mut u32,
    ) -> tresult {
        // SAFETY: Siehe oben. Der Zeiger gilt, bis derselbe Wert neu gesetzt wird, so verlangt es
        // die Schnittstelle.
        unsafe {
            self.read(id, |v| match (v, data.as_mut(), size.as_mut()) {
                (Value::Bytes(bytes), Some(data), Some(size)) => {
                    *data = bytes.as_ptr().cast();
                    *size = bytes.len() as u32;
                    true
                }
                _ => false,
            })
        }
    }
}

/// Ein Strom im Speicher für den Zustand, höchstens [`MAX_STATE`] groß.
#[derive(Default)]
pub(crate) struct Stream(Mutex<(Vec<u8>, usize)>);

impl Class for Stream {
    type Interfaces = (IBStream,);
}

impl Stream {
    pub(crate) fn new(data: &[u8]) -> ComWrapper<Self> {
        ComWrapper::new(Self(Mutex::new((data.to_vec(), 0))))
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        lock(&self.0).0.clone()
    }
}

/// Der Zeiger, den das Plugin als Strom bekommt. Gilt, solange `stream` lebt.
pub(crate) fn stream_ptr(stream: &ComWrapper<Stream>) -> *mut IBStream {
    let stream = stream.as_com_ref::<IBStream>();
    stream.map_or(std::ptr::null_mut(), |s| s.as_ptr())
}

impl IBStreamTrait for Stream {
    unsafe fn read(&self, buffer: *mut c_void, count: i32, done: *mut i32) -> tresult {
        let Ok(count) = usize::try_from(count) else {
            return kInvalidArgument;
        };
        if buffer.is_null() && count > 0 {
            return kInvalidArgument;
        }
        let mut stream = lock(&self.0);
        let (data, at) = &mut *stream;
        let rest = data.get(*at..).unwrap_or_default();
        let len = count.min(rest.len());
        // SAFETY: `buffer` fasst nach VST3 `count` Bytes, `done` ist gültig oder null.
        unsafe {
            if len > 0 {
                std::ptr::copy_nonoverlapping(rest.as_ptr(), buffer.cast(), len);
            }
            if let Some(done) = done.as_mut() {
                *done = len as i32;
            }
        }
        *at += len;
        kResultOk
    }

    unsafe fn write(&self, buffer: *mut c_void, count: i32, done: *mut i32) -> tresult {
        let Ok(count) = usize::try_from(count) else {
            return kInvalidArgument;
        };
        if buffer.is_null() && count > 0 {
            return kInvalidArgument;
        }
        let mut stream = lock(&self.0);
        let (data, at) = &mut *stream;
        let end = at.saturating_add(count);
        if end > MAX_STATE {
            return kResultFalse;
        }
        if data.len() < end {
            data.resize(end, 0);
        }
        // SAFETY: `buffer` hat nach VST3 `count` Bytes, `data` reicht bis `end`, `done` ist gültig
        // oder null.
        unsafe {
            if count > 0 {
                std::ptr::copy_nonoverlapping(buffer.cast(), data[*at..end].as_mut_ptr(), count);
            }
            if let Some(done) = done.as_mut() {
                *done = count as i32;
            }
        }
        *at = end;
        kResultOk
    }

    unsafe fn seek(&self, to: i64, mode: i32, result: *mut i64) -> tresult {
        let mut stream = lock(&self.0);
        let base = match mode as u32 {
            IStreamSeekMode_::kIBSeekSet => 0,
            IStreamSeekMode_::kIBSeekCur => stream.1,
            IStreamSeekMode_::kIBSeekEnd => stream.0.len(),
            _ => return kInvalidArgument,
        };
        let at = (base as i64).checked_add(to);
        let Some(at) = at.filter(|at| (0..=MAX_STATE as i64).contains(at)) else {
            return kInvalidArgument;
        };
        stream.1 = at as usize;
        // SAFETY: Gültig oder null.
        if let Some(result) = unsafe { result.as_mut() } {
            *result = at;
        }
        kResultOk
    }

    unsafe fn tell(&self, at: *mut i64) -> tresult {
        // SAFETY: Gültig oder null.
        match unsafe { at.as_mut() } {
            Some(out) => {
                *out = lock(&self.0).1 as i64;
                kResultOk
            }
            None => kInvalidArgument,
        }
    }
}

/// Der letzte Wert eines Parameters in einem Block.
#[derive(Default)]
struct Queue {
    id: AtomicU32,
    offset: AtomicU32,
    value: AtomicU64,
    filled: AtomicBool,
}

impl Class for Queue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for Queue {
    unsafe fn getParameterId(&self) -> u32 {
        self.id.load(Ordering::Relaxed)
    }

    unsafe fn getPointCount(&self) -> i32 {
        i32::from(self.filled.load(Ordering::Relaxed))
    }

    unsafe fn getPoint(&self, index: i32, offset: *mut i32, value: *mut f64) -> tresult {
        // SAFETY: Das Plugin übergibt gültigen Platz oder null.
        let (Some(offset), Some(value)) = (unsafe { offset.as_mut() }, unsafe { value.as_mut() })
        else {
            return kInvalidArgument;
        };
        if index != 0 || !self.filled.load(Ordering::Relaxed) {
            return kInvalidArgument;
        }
        *offset = self.offset.load(Ordering::Relaxed) as i32;
        *value = f64::from_bits(self.value.load(Ordering::Relaxed));
        kResultOk
    }

    /// Mehrere Punkte desselben Blocks fallen zusammen, der letzte gilt.
    unsafe fn addPoint(&self, offset: i32, value: f64, index: *mut i32) -> tresult {
        self.offset.store(offset.max(0) as u32, Ordering::Relaxed);
        self.value.store(value.to_bits(), Ordering::Relaxed);
        self.filled.store(true, Ordering::Relaxed);
        // SAFETY: Gültig oder null.
        if let Some(index) = unsafe { index.as_mut() } {
            *index = 0;
        }
        kResultOk
    }
}

/// Die Parameter eines Blocks in einer Richtung. Der Platz steht von Anfang an fest.
pub(crate) struct Changes {
    queues: Vec<ComWrapper<Queue>>,
    used: AtomicUsize,
}

impl Class for Changes {
    type Interfaces = (IParameterChanges,);
}

impl Changes {
    pub(crate) fn new(room: usize) -> ComWrapper<Self> {
        ComWrapper::new(Self {
            queues: (0..room)
                .map(|_| ComWrapper::new(Queue::default()))
                .collect(),
            used: AtomicUsize::new(0),
        })
    }

    fn used(&self) -> &[ComWrapper<Queue>] {
        let used = self.used.load(Ordering::Relaxed);
        self.queues.get(..used).unwrap_or_default()
    }

    /// Die Schlange eines Parameters, neu oder schon begonnen. `None`, wenn alle vergeben sind.
    fn queue(&self, id: u32) -> Option<(usize, &ComWrapper<Queue>)> {
        let used = self.used();
        let known = used.iter().position(|q| q.id.load(Ordering::Relaxed) == id);
        let at = known.unwrap_or(used.len());
        let queue = self.queues.get(at)?;
        if known.is_none() {
            queue.id.store(id, Ordering::Relaxed);
            queue.filled.store(false, Ordering::Relaxed);
            self.used.store(at + 1, Ordering::Relaxed);
        }
        Some((at, queue))
    }

    /// Legt einen Wert ab dem Anfang des Blocks ab.
    pub(crate) fn put(&self, id: u32, value: f64) {
        if let Some((_, queue)) = self.queue(id) {
            // SAFETY: Kein Zeiger, der Index wird nicht verlangt.
            unsafe { queue.addPoint(0, value, std::ptr::null_mut()) };
        }
    }

    pub(crate) fn clear(&self) {
        self.used.store(0, Ordering::Relaxed);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.used().is_empty()
    }

    /// Kennung und Wert aller Schlangen mit Inhalt.
    pub(crate) fn values(&self) -> impl Iterator<Item = (u32, f64)> {
        let filled = self.used().iter();
        filled
            .filter(|q| q.filled.load(Ordering::Relaxed))
            .map(|q| {
                let value = f64::from_bits(q.value.load(Ordering::Relaxed));
                (q.id.load(Ordering::Relaxed), value)
            })
    }
}

fn queue_ptr(queue: &ComWrapper<Queue>) -> *mut IParamValueQueue {
    let queue = queue.as_com_ref::<IParamValueQueue>();
    queue.map_or(std::ptr::null_mut(), |q| q.as_ptr())
}

impl IParameterChangesTrait for Changes {
    unsafe fn getParameterCount(&self) -> i32 {
        self.used().len() as i32
    }

    unsafe fn getParameterData(&self, index: i32) -> *mut IParamValueQueue {
        let queue = usize::try_from(index).ok().and_then(|i| self.used().get(i));
        queue.map_or(std::ptr::null_mut(), queue_ptr)
    }

    unsafe fn addParameterData(&self, id: *const u32, index: *mut i32) -> *mut IParamValueQueue {
        // SAFETY: Das Plugin übergibt eine Kennung oder null.
        let Some((at, queue)) = unsafe { id.as_ref() }.and_then(|id| self.queue(*id)) else {
            return std::ptr::null_mut();
        };
        // SAFETY: Gültig oder null.
        if let Some(index) = unsafe { index.as_mut() } {
            *index = at as i32;
        }
        queue_ptr(queue)
    }
}

/// Die Noten eines Blocks. Die Sperre ist nie umkämpft, nur der Audio Thread fasst sie an.
pub(crate) struct Events(Mutex<Vec<Event>>);

impl Class for Events {
    type Interfaces = (IEventList,);
}

impl Events {
    pub(crate) fn new(room: usize) -> ComWrapper<Self> {
        ComWrapper::new(Self(Mutex::new(Vec::with_capacity(room))))
    }

    /// Legt ein Ereignis ab, solange Platz ist.
    pub(crate) fn put(&self, event: Event) {
        let mut events = lock(&self.0);
        if events.len() < events.capacity() {
            events.push(event);
        }
    }

    pub(crate) fn clear(&self) {
        lock(&self.0).clear();
    }
}

impl IEventListTrait for Events {
    unsafe fn getEventCount(&self) -> i32 {
        lock(&self.0).len() as i32
    }

    unsafe fn getEvent(&self, index: i32, out: *mut Event) -> tresult {
        let index = usize::try_from(index).ok();
        let event = index.and_then(|i| lock(&self.0).get(i).copied());
        // SAFETY: Das Plugin übergibt gültigen Platz oder null.
        match (event, unsafe { out.as_mut() }) {
            (Some(event), Some(out)) => {
                *out = event;
                kResultOk
            }
            _ => kInvalidArgument,
        }
    }

    /// Als Ausgang: Noten des Plugins gehen nirgendwohin.
    unsafe fn addEvent(&self, _event: *mut Event) -> tresult {
        kResultOk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_reads_what_was_written_and_seeks() {
        let stream = Stream::new(b"");
        let mut done = 0;
        let mut data = *b"abcd";
        let mut out = [0u8; 8];
        // SAFETY: Alle Zeiger zeigen auf lebende Felder der genannten Größe.
        unsafe {
            assert_eq!(
                stream.write(data.as_mut_ptr().cast(), 4, &mut done),
                kResultOk
            );
            let mut at = 0;
            assert_eq!(stream.seek(-3, 2, &mut at), kResultOk);
            assert_eq!(at, 1);
            assert_eq!(
                stream.read(out.as_mut_ptr().cast(), 8, &mut done),
                kResultOk
            );
            assert_eq!((done, &out[..3]), (3, &b"bcd"[..]));
            assert_ne!(stream.seek(-9, 0, std::ptr::null_mut()), kResultOk);
            assert_eq!(stream.seek(MAX_STATE as i64, 0, &mut at), kResultOk);
            assert_ne!(
                stream.write(data.as_mut_ptr().cast(), 1, &mut done),
                kResultOk
            );
            assert_eq!(
                stream.read(out.as_mut_ptr().cast(), 8, &mut done),
                kResultOk
            );
            assert_eq!(done, 0);
        }
        assert_eq!(stream.bytes(), b"abcd");
    }

    #[test]
    fn changes_keep_the_last_value_and_never_grow() {
        let changes = Changes::new(2);
        changes.put(7, 0.1);
        changes.put(8, 0.2);
        changes.put(7, 0.3);
        changes.put(9, 0.4);
        assert_eq!(changes.values().collect::<Vec<_>>(), [(7, 0.3), (8, 0.2)]);
        // SAFETY: Nur Indizes, das Ergebnis wird nicht benutzt.
        unsafe {
            assert!(changes.getParameterData(2).is_null());
            assert!(changes.getParameterData(-1).is_null());
        }
        changes.clear();
        assert!(changes.is_empty());
    }

    fn synced(params: &Params) -> Vec<(u32, f64)> {
        let mut out = Vec::new();
        params.sync(|id, value| out.push((id, value)));
        out
    }

    #[test]
    fn a_held_parameter_is_synced_after_its_release() {
        let params = Params::new([(7, 1.0, false, 0.0), (8, 1.0, false, 0.0)].into_iter());
        let held = params.get(7).unwrap();
        held.held.store(true, Ordering::Release);
        params.processed(held, 0.5);
        params.processed(params.get(8).unwrap(), 0.25);
        assert_eq!(synced(&params), [(8, 0.25)]);
        assert!(synced(&params).is_empty());
        assert!(!held.settled(), "die Bedienung hinkt nach");
        params.release_all();
        assert_eq!(synced(&params), [(7, 0.5)]);
        assert!(held.settled());
        assert!(synced(&params).is_empty());
    }

    #[test]
    fn a_message_carries_values_by_name() {
        let message = Message::default();
        let list = &message.attributes;
        let (mut int, mut bytes, mut size) = (0, std::ptr::null(), 0);
        let mut text = [9u16; 3];
        // SAFETY: Alle Zeiger zeigen auf lebende Felder der genannten Größe.
        unsafe {
            message.setMessageID(c"hallo".as_ptr());
            assert_eq!(owned(message.getMessageID()).as_c_str(), c"hallo");
            list.setInt(c"i".as_ptr(), 42);
            assert_eq!(list.getInt(c"i".as_ptr(), &mut int), kResultOk);
            assert_ne!(list.getFloat(c"i".as_ptr(), &mut 0.0), kResultOk);
            assert_ne!(list.getInt(c"x".as_ptr(), &mut int), kResultOk);
            list.setString(c"s".as_ptr(), [97, 98, 99, 0].as_ptr());
            assert_eq!(
                list.getString(c"s".as_ptr(), text.as_mut_ptr(), 6),
                kResultOk
            );
            list.setBinary(c"b".as_ptr(), [1u8, 2].as_ptr().cast(), 2);
            assert_eq!(
                list.getBinary(c"b".as_ptr(), &mut bytes, &mut size),
                kResultOk
            );
            assert_eq!(std::slice::from_raw_parts(bytes.cast::<u8>(), 2), [1, 2]);
        }
        assert_eq!((int, size, text), (42, 2, [97, 98, 0]));
    }

    #[test]
    fn params_travel_to_the_controller_once_unless_held() {
        let params = Params::new([(5, 1.0, false, 0.0), (3, 4.0, false, 0.5)].into_iter());
        let sync = || {
            let mut got = Vec::new();
            params.sync(|id, v| got.push((id, v)));
            got
        };
        assert_eq!(sync(), []);
        params.processed(params.get(5).unwrap(), 0.25);
        assert_eq!(sync(), [(5, 0.25)]);
        assert_eq!(sync(), []);
        let held = params.get(3).unwrap();
        held.held.store(true, Ordering::Relaxed);
        params.processed(held, 1.0);
        assert_eq!(sync(), []);
    }

    #[test]
    fn a_rect_must_make_sense() {
        let rect = |left, top, right, bottom| ViewRect {
            left,
            top,
            right,
            bottom,
        };
        let size = rect_size(&rect(10, 10, 110, 60)).unwrap();
        assert_eq!((size.width, size.height), (100, 50));
        assert!(rect_size(&rect(0, 0, 0, 10)).is_none());
        assert!(rect_size(&rect(i32::MIN, 0, i32::MAX, 10)).is_none());
    }
}
