//! Das Fenster eines LV2 Plugins im Host Prozess (Erweiterung `ui`): die Arten `X11UI`, `Gtk3UI`
//! und `GtkUI`.
//!
//! LV2 trennt Oberfläche und Plugin: die Oberfläche ist eine eigene Bibliothek und spricht mit dem
//! Plugin nur über dessen Anschlüsse. Reglerwerte gehen über den Briefkasten des Host Prozesses,
//! Ereignisse über zwei Rohre ([`Pipe`]). Mit X11 läuft alles hier im
//! Haupt Thread, mit GTK in dem aus `gtk_thread`.

use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use clack_extensions::gui::GuiSize;
use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
use livi::{Features, World};
use lv2_sys::{
    LV2_Extension_Data_Feature, LV2_Feature, LV2_Options_Option, LV2_URID_Map, LV2_URID_Unmap,
    LV2UI_Descriptor, LV2UI_Handle, LV2UI_Idle_Interface, LV2UI_Port_Map, LV2UI_Resize,
};

use crate::gtk::{self, Plug};
use crate::host_callbacks::Signals;
use crate::plugin_host::Mailbox;
use crate::plugin_host::lv2::{MAX_UI_EVENT, Shared};

/// Platz in einem Rohr. Was nicht passt, fällt weg, das Plugin schickt Anzeigen laufend neu.
const PIPE_BYTES: usize = 256 << 10;
/// Kopf eines Eintrags: Anschluss, Art, Länge.
const HEAD: usize = 12;
/// Kein Anschluss mit diesem Symbol.
const NO_PORT: u32 = u32::MAX;
/// Bilder je Sekunde, die eine Oberfläche von sich aus zeichnen soll.
const UPDATE_RATE: f32 = 30.0;

/// Ereignisse zwischen Audio Thread und Fenster. Der Platz steht von Anfang an fest. Der Audio Thread
/// wartet nie auf die Sperre: ist sie belegt, nimmt er die Ereignisse im nächsten Block, und seine
/// eigenen (Anzeigen) fallen weg. Das Fenster wartet, eine Bitte des Nutzers darf nicht fehlen.
pub(crate) struct Pipe(Mutex<Vec<u8>>);

impl Pipe {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(Vec::with_capacity(PIPE_BYTES)))
    }

    /// Legt ein Ereignis ab, ohne zu warten. `false`, wenn es wegfällt.
    pub(crate) fn put(&self, port: u32, kind: u32, bytes: &[u8]) -> bool {
        let buffer = self.0.try_lock();
        buffer.is_ok_and(|mut b| Self::push(&mut b, port, kind, bytes))
    }

    /// Dasselbe für das Fenster: wartet auf die Sperre.
    fn send(&self, port: u32, kind: u32, bytes: &[u8]) -> bool {
        let mut buffer = self.0.lock().unwrap_or_else(|e| e.into_inner());
        Self::push(&mut buffer, port, kind, bytes)
    }

    /// Verwirft alles.
    pub(crate) fn clear(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn push(buffer: &mut Vec<u8>, port: u32, kind: u32, bytes: &[u8]) -> bool {
        let Ok(len) = u32::try_from(bytes.len()) else {
            return false;
        };
        if buffer.len() + HEAD + bytes.len() > PIPE_BYTES {
            return false;
        }
        for word in [port, kind, len] {
            buffer.extend_from_slice(&word.to_ne_bytes());
        }
        buffer.extend_from_slice(bytes);
        true
    }

    /// Nimmt alle Ereignisse in ihrer Reihenfolge: Anschluss, Art, Inhalt.
    pub(crate) fn take(&self, mut each: impl FnMut(u32, u32, &[u8])) {
        let Ok(mut buffer) = self.0.try_lock() else {
            return;
        };
        let mut rest = buffer.as_slice();
        while let Some((head, tail)) = rest.split_at_checked(HEAD) {
            let word = |i: usize| {
                let bytes = head.get(i * 4..i * 4 + 4).and_then(|b| b.try_into().ok());
                bytes.map_or(0, u32::from_ne_bytes)
            };
            let Some((body, next)) = tail.split_at_checked(word(2) as usize) else {
                break;
            };
            each(word(0), word(1), body);
            rest = next;
        }
        buffer.clear();
    }
}

/// Was das Fenster vom Host Prozess braucht.
pub(crate) struct Link {
    pub(crate) shared: Arc<Shared>,
    pub(crate) signals: Arc<Signals>,
    pub(crate) features: Arc<Features>,
    pub(crate) mailbox: Arc<Mailbox>,
    pub(crate) sample_rate: f32,
    /// Fragt das Plugin nach einer Erweiterung, für `data-access`.
    pub(crate) extension_data: DataAccess,
}

pub(crate) type DataAccess = Option<extern "C" fn(*const c_char) -> *const c_void>;

/// Eine Oberfläche, die Arpeo öffnen kann.
pub(crate) struct Found {
    uri: CString,
    plugin: CString,
    binary: PathBuf,
    bundle: CString,
    /// Aus welcher Version von GTK die Oberfläche ist, sonst X11.
    gtk: Option<gtk::Version>,
    /// Der Nutzer soll die Größe nicht ändern.
    fixed: bool,
}

/// Was die Rückrufe der Oberfläche erreichen. Liegt fest auf dem Heap, solange sie lebt.
struct Controller {
    link: Link,
    event_transfer: u32,
    /// Was die Oberfläche als Werte kennt, in der Reihenfolge von [`Shared::controls`].
    sent: Vec<Cell<f32>>,
}

/// Eine offene Oberfläche.
pub(crate) struct Ui {
    descriptor: *const LV2UI_Descriptor,
    handle: LV2UI_Handle,
    idle: Option<LV2UI_Idle_Interface>,
    resize: Option<LV2UI_Resize>,
    /// Der Platz im Fenster und die Kennung zum Einbetten, nur mit GTK.
    plug: Option<(Plug, u32)>,
    fixed: bool,
    controller: Box<Controller>,
    _support: Support,
}

/// Was die Funktionen, die der Host anbietet, an Speicher brauchen.
struct Support {
    _map: Box<LV2_URID_Map>,
    _unmap: Box<LV2_URID_Unmap>,
    _resize: Box<LV2UI_Resize>,
    _ports: Box<LV2UI_Port_Map>,
    _data: Box<LV2_Extension_Data_Feature>,
    _numbers: Box<[f32; 3]>,
    _options: Box<[LV2_Options_Option; 4]>,
    _features: Vec<LV2_Feature>,
}

const UI: &str = "http://lv2plug.in/ns/extensions/ui#";

const PARENT: &CStr = c"http://lv2plug.in/ns/extensions/ui#parent";
const FIXED: &CStr = c"http://lv2plug.in/ns/extensions/ui#noUserResize";

/// Was der Host einer Oberfläche bietet.
const OFFERED: [&CStr; 11] = [
    c"http://lv2plug.in/ns/ext/urid#map",
    c"http://lv2plug.in/ns/ext/urid#unmap",
    c"http://lv2plug.in/ns/extensions/ui#resize",
    c"http://lv2plug.in/ns/extensions/ui#portMap",
    c"http://lv2plug.in/ns/ext/options#options",
    PARENT,
    c"http://lv2plug.in/ns/ext/instance-access",
    c"http://lv2plug.in/ns/extensions/ui#idleInterface",
    // Die Bibliothek bleibt ohnehin geladen.
    c"http://lv2plug.in/ns/extensions/ui#makeResident",
    c"http://lv2plug.in/ns/ext/data-access",
    FIXED,
];

impl Found {
    /// Ob die Oberfläche GTK braucht und damit dessen Thread.
    pub(crate) fn needs_gtk(&self) -> bool {
        self.gtk.is_some()
    }
}

impl Ui {
    /// Sucht eine Oberfläche, die nichts Unbekanntes verlangt. X11 geht vor, GTK zählt nur, wenn es
    /// auf dem Rechner ist.
    pub(crate) fn find(world: &World, plugin: &livi::Plugin) -> Option<Found> {
        let kinds = [
            ("X11UI", None),
            ("Gtk3UI", Some(gtk::Version::Three)),
            ("GtkUI", Some(gtk::Version::Two)),
        ];
        kinds.into_iter().find_map(|(kind, version)| {
            Self::find_kind(world, plugin, &format!("{UI}{kind}"), version)
        })
    }

    fn find_kind(
        world: &World,
        plugin: &livi::Plugin,
        kind: &str,
        gtk: Option<gtk::Version>,
    ) -> Option<Found> {
        let raw = world.raw();
        let kind = raw.new_uri(kind);
        let required = raw.new_uri("http://lv2plug.in/ns/lv2core#requiredFeature");
        let optional = raw.new_uri("http://lv2plug.in/ns/lv2core#optionalFeature");
        let fixed = raw.new_uri(&FIXED.to_string_lossy());
        let uis = plugin.raw().uis()?;
        uis.iter().filter(|ui| ui.is_a(&kind)).find_map(|ui| {
            let uri = ui.uri();
            // Die Beschreibung steht oft in einer eigenen Datei.
            let _ = raw.load_resource(&uri);
            let unknown = raw.find_nodes(Some(&uri), &required, None).iter().any(|f| {
                let name = f.as_uri().unwrap_or_default();
                !OFFERED.iter().any(|o| o.to_bytes() == name.as_bytes())
            });
            if unknown || gtk.is_some_and(|v| !gtk::available(v)) {
                return None;
            }
            let has = |predicate| {
                let found = raw.find_nodes(Some(&uri), predicate, Some(&fixed));
                found.iter().next().is_some()
            };
            Some(Found {
                uri: CString::new(uri.as_uri()?).ok()?,
                plugin: CString::new(plugin.uri()).ok()?,
                binary: PathBuf::from(ui.binary_uri()?.path()?.1),
                bundle: CString::new(ui.bundle_uri()?.path()?.1).ok()?,
                gtk,
                fixed: has(&required) || has(&optional),
            })
        })
    }

    /// Lädt die Oberfläche und bettet sie in das Fenster `parent` ein.
    ///
    /// # Safety
    ///
    /// Fremder Code, nur im eigenen Host Prozess. `parent` und `instance` müssen länger leben als
    /// die Oberfläche.
    pub(crate) unsafe fn open(
        found: Found,
        link: Link,
        parent: u32,
        instance: *mut c_void,
    ) -> Result<Self, String> {
        let mut plug = found.gtk.map(|v| Plug::new(v, parent)).transpose()?;
        // SAFETY: Vertrag von `open`, das Laden führt fremden Code aus.
        let library = unsafe { Library::open(Some(&found.binary), RTLD_NOW | RTLD_LOCAL) }
            .map_err(|e| format!("Oberfläche nicht ladbar: {e}"))?;
        // SAFETY: LV2 schreibt Name und Form dieser Funktion vor.
        let descriptor = unsafe { find_descriptor(&library, &found.uri) };
        // Nie entladen: viele Baukästen vertragen das nicht, und der Prozess endet bald.
        std::mem::forget(library);
        let descriptor = descriptor.ok_or("Oberfläche fehlt in ihrer Datei")?;
        // SAFETY: Der Zeiger kommt aus der geladenen Bibliothek und gilt, solange sie geladen ist.
        let table = unsafe { &*descriptor };
        let instantiate = table.instantiate.ok_or("Oberfläche ohne Anfang")?;

        let event_transfer = link
            .features
            .urid(c"http://lv2plug.in/ns/ext/atom#eventTransfer");
        let sent = vec![Cell::new(f32::NAN); link.shared.controls.len()];
        let controller = Box::new(Controller {
            sent,
            link,
            event_transfer,
        });
        let this: *const Controller = &raw const *controller;
        let support = Support::new(this, parent, instance, &controller.link);
        // Mit GTK liefert die Oberfläche ein Bedienelement, statt sich selbst einzubetten.
        let wanted = |uri: &CStr| plug.is_none() || uri != PARENT;
        let mut list: Vec<*const LV2_Feature> = support
            ._features
            .iter()
            .zip(OFFERED)
            .filter(|(_, uri)| wanted(uri))
            .map(|(f, _)| &raw const *f)
            .collect();
        list.push(std::ptr::null());
        let mut widget = std::ptr::null_mut();
        // SAFETY: Alle Zeiger leben mindestens so lange wie die Oberfläche: die Texte bis zum Ende
        // des Aufrufs, wie LV2 es verlangt, `controller` und `support` liegen in `Ui`.
        let handle = unsafe {
            instantiate(
                descriptor,
                found.plugin.as_ptr(),
                found.bundle.as_ptr(),
                Some(write),
                this.cast_mut().cast(),
                &mut widget,
                list.as_ptr(),
            )
        };
        if handle.is_null() {
            return Err("Oberfläche startet nicht".into());
        }
        // SAFETY: `extension_data` liefert für diese Kennungen Zeiger auf genau diese Strukturen
        // oder null, sie liegen fest in der Bibliothek.
        let extension = |uri: &CStr| {
            table
                .extension_data
                .map_or(std::ptr::null(), |get| unsafe { get(uri.as_ptr()) })
        };
        // SAFETY: Wie eben.
        let idle = unsafe {
            extension(c"http://lv2plug.in/ns/extensions/ui#idleInterface")
                .cast::<LV2UI_Idle_Interface>()
                .as_ref()
        };
        // SAFETY: Wie eben.
        let resize = unsafe {
            extension(c"http://lv2plug.in/ns/extensions/ui#resize")
                .cast::<LV2UI_Resize>()
                .as_ref()
        };
        let mut embedded = 0;
        if let Some(plug) = &mut plug {
            if widget.is_null() {
                if let Some(cleanup) = table.cleanup {
                    // SAFETY: Der Griff ist gültig und wird danach nicht mehr benutzt.
                    unsafe { cleanup(handle) };
                }
                return Err("Oberfläche ohne Inhalt".into());
            }
            // SAFETY: Die Art der Oberfläche verspricht hier ein `GtkWidget` dieser Version.
            let (id, size) = unsafe { plug.fill(widget) };
            controller.link.signals.wish_size(size);
            embedded = id;
        }
        let mut ui = Self {
            plug: plug.map(|plug| (plug, embedded)),
            fixed: found.fixed,
            descriptor,
            handle,
            idle: idle.copied(),
            resize: resize.copied(),
            controller,
            _support: support,
        };
        ui.report();
        Ok(ui)
    }

    /// Meldet geänderte Werte und Ereignisse des Plugins und lässt die Oberfläche arbeiten.
    /// `false`, wenn sie sich geschlossen hat.
    pub(crate) fn idle(&mut self) -> bool {
        self.report();
        if let Some((plug, _)) = &mut self.plug
            && let Some(size) = plug.idle()
        {
            self.controller.link.signals.wish_size(size);
        }
        let Some(idle) = self.idle.and_then(|i| i.idle) else {
            return true;
        };
        // SAFETY: Der Griff gehört dieser Oberfläche und lebt, immer im selben Thread wie verlangt.
        unsafe { idle(self.handle) == 0 }
    }

    fn report(&mut self) {
        // SAFETY: Der Zeiger gilt, solange die Bibliothek geladen ist, also immer.
        let Some(port_event) = (unsafe { (*self.descriptor).port_event }) else {
            return;
        };
        let handle = self.handle;
        let link = &self.controller.link;
        for (control, sent) in link.shared.controls.iter().zip(&self.controller.sent) {
            let value = control.get();
            if value.to_bits() != sent.get().to_bits() {
                sent.set(value);
                // SAFETY: Protokoll 0 ist ein `float`, er lebt während des Aufrufs.
                unsafe { port_event(handle, control.index, 4, 0, (&raw const value).cast()) };
            }
        }
        let transfer = self.controller.event_transfer;
        // Erst kopieren: die Oberfläche darf im Aufruf antworten, und der Audio Thread soll das
        // Rohr nicht so lange belegt finden.
        let mut events: Vec<(u32, Vec<u64>, usize)> = Vec::new();
        link.shared.to_ui.take(|port, kind, bytes| {
            events.push((port, atom(kind, bytes), 8 + bytes.len()));
        });
        for (port, words, size) in events {
            // SAFETY: Ein Atom mit Kopf, auf acht Bytes ausgerichtet, wie das Protokoll es verlangt.
            unsafe { port_event(handle, port, size as u32, transfer, words.as_ptr().cast()) };
        }
    }

    /// Ob die Oberfläche eine Größe vom Nutzer annimmt.
    pub(crate) fn resizable(&self) -> bool {
        let own = self.resize.is_some_and(|r| r.ui_resize.is_some());
        !self.fixed && (own || self.plug.is_some())
    }

    /// Das Fenster, das der Host noch einbetten und zeigen muss.
    pub(crate) fn embedded(&self) -> Option<u32> {
        self.plug.as_ref().map(|(_, id)| *id)
    }

    pub(crate) fn resized(&mut self, size: GuiSize) {
        if let Some((plug, _)) = &self.plug {
            return plug.resize(size);
        }
        let (Ok(width), Ok(height)) = (c_int::try_from(size.width), c_int::try_from(size.height))
        else {
            return;
        };
        if let Some(resize) = self.resize.and_then(|r| r.ui_resize) {
            // SAFETY: Als Erweiterung der Oberfläche nimmt die Funktion deren Griff.
            unsafe { resize(self.handle, width, height) };
        }
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        if let Some((plug, _)) = &mut self.plug {
            plug.release();
        }
        // SAFETY: Der Griff gehört dieser Oberfläche und wird danach nicht mehr benutzt.
        unsafe {
            if let Some(cleanup) = (*self.descriptor).cleanup {
                cleanup(self.handle);
            }
        }
    }
}

/// Ein Atom aus Art und Inhalt, auf acht Bytes ausgerichtet.
fn atom(kind: u32, bytes: &[u8]) -> Vec<u64> {
    let mut out = vec![0u64; (8 + bytes.len()).div_ceil(8)];
    let head = [bytes.len() as u32, kind];
    let head = head.into_iter().flat_map(u32::to_ne_bytes);
    let mut all = head.chain(bytes.iter().copied());
    for word in &mut out {
        *word = u64::from_ne_bytes(std::array::from_fn(|_| all.next().unwrap_or(0)));
    }
    out
}

/// # Safety
///
/// `library` muss eine LV2 Oberfläche sein.
unsafe fn find_descriptor(library: &Library, uri: &CStr) -> Option<*const LV2UI_Descriptor> {
    type Get = unsafe extern "C" fn(u32) -> *const LV2UI_Descriptor;
    // SAFETY: LV2 schreibt Name und Form vor.
    let get = unsafe { library.get::<Get>(b"lv2ui_descriptor\0") }.ok()?;
    for index in 0..1024 {
        // SAFETY: Der Index läuft lückenlos ab 0, null beendet die Liste.
        let descriptor = unsafe { get(index) };
        // SAFETY: Nicht null, also ein gültiger Eintrag der Bibliothek mit gültigem Namen.
        let found = unsafe { CStr::from_ptr(descriptor.as_ref()?.URI) };
        if found == uri {
            return Some(descriptor);
        }
    }
    None
}

impl Support {
    fn new(controller: *const Controller, parent: u32, instance: *mut c_void, link: &Link) -> Self {
        let handle: *mut c_void = controller.cast_mut().cast();
        let map = Box::new(LV2_URID_Map {
            handle,
            map: Some(map_uri),
        });
        let unmap = Box::new(LV2_URID_Unmap {
            handle,
            unmap: Some(unmap_uri),
        });
        let resize = Box::new(LV2UI_Resize {
            handle,
            ui_resize: Some(wish_size),
        });
        let ports = Box::new(LV2UI_Port_Map {
            handle,
            port_index: Some(port_index),
        });
        let access = Box::new(LV2_Extension_Data_Feature {
            data_access: Some(link.extension_data.unwrap_or(no_data)),
        });
        let numbers = Box::new([link.sample_rate, UPDATE_RATE, 1.0]);
        let float = link.features.urid(c"http://lv2plug.in/ns/ext/atom#Float");
        let option = |key: &CStr, at: usize| LV2_Options_Option {
            context: 0,
            subject: 0,
            key: link.features.urid(key),
            size: 4,
            type_: float,
            value: (&raw const numbers[at]).cast(),
        };
        let options = Box::new([
            option(c"http://lv2plug.in/ns/ext/parameters#sampleRate", 0),
            option(c"http://lv2plug.in/ns/extensions/ui#updateRate", 1),
            option(c"http://lv2plug.in/ns/extensions/ui#scaleFactor", 2),
            LV2_Options_Option {
                context: 0,
                subject: 0,
                key: 0,
                size: 0,
                type_: 0,
                value: std::ptr::null(),
            },
        ]);
        // In der Reihenfolge von `OFFERED`.
        let data: [*mut c_void; 11] = [
            (&raw const *map).cast_mut().cast(),
            (&raw const *unmap).cast_mut().cast(),
            (&raw const *resize).cast_mut().cast(),
            (&raw const *ports).cast_mut().cast(),
            options.as_ptr().cast_mut().cast(),
            std::ptr::without_provenance_mut(parent as usize),
            instance,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            (&raw const *access).cast_mut().cast(),
            std::ptr::null_mut(),
        ];
        let features = OFFERED
            .iter()
            .zip(data)
            .map(|(uri, data)| LV2_Feature {
                URI: uri.as_ptr(),
                data,
            })
            .collect();
        Self {
            _map: map,
            _unmap: unmap,
            _resize: resize,
            _ports: ports,
            _data: access,
            _numbers: numbers,
            _options: options,
            _features: features,
        }
    }
}

/// Der [`Controller`] hinter einem Griff.
///
/// # Safety
///
/// `handle` muss der Griff sein, den [`Ui::open`] der Oberfläche gab, und sie muss leben.
unsafe fn controller<'a>(handle: *mut c_void) -> Option<&'a Controller> {
    // SAFETY: Vertrag der Funktion. Der `Controller` liegt fest auf dem Heap, bis `Ui` fällt.
    unsafe { handle.cast::<Controller>().as_ref() }
}

/// Die Oberfläche setzt einen Regler oder schickt ein Ereignis.
unsafe extern "C" fn write(
    handle: *mut c_void,
    port: u32,
    size: u32,
    protocol: u32,
    buffer: *const c_void,
) {
    // SAFETY: Den Griff gab `Ui::open`.
    let Some(controller) = (unsafe { controller(handle) }) else {
        return;
    };
    if buffer.is_null() {
        return;
    }
    let link = &controller.link;
    if protocol == 0 && size == 4 {
        // SAFETY: Protokoll 0 verspricht einen `float`, seine Ausrichtung ist nicht garantiert.
        let value = unsafe { buffer.cast::<f32>().read_unaligned() };
        if value.is_finite() {
            crate::plugin_host::set(&link.mailbox, port, f64::from(value));
            // Der Wert gilt sofort als bekannt, sonst meldete der nächste Durchlauf der Oberfläche
            // noch den alten und der Regler spränge unter dem Zeiger zurück.
            if let Some(at) = link.shared.position(port) {
                link.shared.controls[at].set(value);
                controller.sent[at].set(value);
            }
            link.signals.changed.store(true, Ordering::Release);
        }
    } else if protocol == controller.event_transfer && size >= 8 {
        // SAFETY: Das Protokoll verspricht `size` Bytes, die mit dem Kopf eines Atoms beginnen.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.cast::<u8>(), size as usize) };
        let (head, body) = bytes.split_at(8);
        let word = |i: usize| u32::from_ne_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        if let Some(body) = body.get(..word(0) as usize) {
            let fits = body.len() <= MAX_UI_EVENT;
            if !(fits && link.shared.to_plugin.send(port, word(4), body)) {
                eprintln!("Ereignis der Oberfläche verworfen: {} Bytes", body.len());
            }
        }
    }
}

/// Für ein Plugin ohne Erweiterungen. Eine Oberfläche ruft `data-access` ungeprüft auf.
extern "C" fn no_data(_uri: *const c_char) -> *const c_void {
    std::ptr::null()
}

unsafe extern "C" fn map_uri(handle: *mut c_void, uri: *const c_char) -> u32 {
    // SAFETY: Den Griff gab `Ui::open`, der Text endet mit NUL.
    unsafe {
        match controller(handle) {
            Some(c) if !uri.is_null() => c.link.features.urid(CStr::from_ptr(uri)),
            _ => 0,
        }
    }
}

unsafe extern "C" fn unmap_uri(handle: *mut c_void, urid: u32) -> *const c_char {
    // SAFETY: Den Griff gab `Ui::open`.
    let text = unsafe { controller(handle) }.and_then(|c| c.link.features.uri(urid));
    // `livi` hält seine Texte als `CString`, hinter dem Text steht also ein NUL.
    text.map_or(std::ptr::null(), |t| t.as_ptr().cast())
}

unsafe extern "C" fn wish_size(handle: *mut c_void, width: c_int, height: c_int) -> c_int {
    // SAFETY: Den Griff gab `Ui::open`.
    let Some(controller) = (unsafe { controller(handle) }) else {
        return 1;
    };
    match (u32::try_from(width), u32::try_from(height)) {
        (Ok(width @ 1..=16_384), Ok(height @ 1..=16_384)) => {
            controller.link.signals.wish_size(GuiSize { width, height });
            0
        }
        _ => 1,
    }
}

unsafe extern "C" fn port_index(handle: *mut c_void, symbol: *const c_char) -> u32 {
    // SAFETY: Den Griff gab `Ui::open`, der Text endet mit NUL.
    unsafe {
        match controller(handle) {
            Some(c) if !symbol.is_null() => {
                let symbol = CStr::from_ptr(symbol).to_bytes();
                let mut ports = c.link.shared.symbols.iter();
                let found = ports.find(|(name, _)| name.as_bytes() == symbol);
                found.map_or(NO_PORT, |(_, index)| *index)
            }
            _ => NO_PORT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipe_keeps_order_and_drops_what_does_not_fit() {
        let pipe = Pipe::new();
        assert!(pipe.put(3, 7, b"abc"));
        assert!(pipe.put(4, 8, b""));
        assert!(!pipe.put(5, 9, &vec![0; PIPE_BYTES]));
        let mut got = Vec::new();
        pipe.take(|port, kind, bytes| got.push((port, kind, bytes.to_vec())));
        assert_eq!(got, [(3, 7, b"abc".to_vec()), (4, 8, Vec::new())]);
        pipe.take(|_, _, _| panic!("leer"));
    }

    #[test]
    fn an_atom_starts_with_size_and_kind() {
        let words = atom(9, &[1, 2, 3]);
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_ne_bytes()).collect();
        assert_eq!(bytes[..4], 3u32.to_ne_bytes());
        assert_eq!(bytes[4..8], 9u32.to_ne_bytes());
        assert_eq!(bytes[8..], [1, 2, 3, 0, 0, 0, 0, 0]);
    }
}
