//! Bettet Oberflächen aus GTK 2 oder GTK 3 in das Fenster des Host Prozesses ein.
//!
//! Solche LV2 Oberflächen liefern ein Bedienelement statt eines Fensters und erwarten, dass der
//! Host selbst mit GTK läuft. Der Host Prozess lädt GTK deshalb zur Laufzeit, nur für ein Plugin,
//! das es braucht, und steckt das Bedienelement über XEmbed (`GtkPlug`) in sein X11 Fenster. Alles
//! hier läuft im Thread aus `gtk_thread`.

use std::ffi::{c_char, c_int, c_ulong, c_void};
use std::marker::PhantomData;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use clack_extensions::gui::GuiSize;
use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

/// So lange darf GTK je Runde arbeiten, danach sind wieder Anfragen der DAW an der Reihe.
const TURN: Duration = Duration::from_millis(20);

/// Die Version von GTK. Beide zugleich verträgt ein Prozess nicht, es zählt die erste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Version {
    Two,
    Three,
}

type Widget = *mut c_void;

/// `GtkRequisition`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Requisition {
    width: c_int,
    height: c_int,
}

/// Die gebrauchten Funktionen, mit der Form aus den Kopfdateien von GTK.
struct Functions {
    init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int,
    disable_setlocale: unsafe extern "C" fn(),
    /// Nur GTK 3, sonst nähme es unter Wayland das falsche Fenstersystem.
    allow_backends: Option<unsafe extern "C" fn(*const c_char)>,
    /// Die Kennung ist in GTK 2 ein `guint32`, hier passt sie in dasselbe Register.
    plug_new: unsafe extern "C" fn(c_ulong) -> Widget,
    plug_id: unsafe extern "C" fn(Widget) -> c_ulong,
    add: unsafe extern "C" fn(Widget, Widget),
    show_all: unsafe extern "C" fn(Widget),
    destroy: unsafe extern "C" fn(Widget),
    /// Die gewünschte Größe: in GTK 2 `gtk_widget_size_request`.
    request: Option<unsafe extern "C" fn(Widget, *mut Requisition)>,
    /// Dasselbe in GTK 3: kleinste und natürliche Größe.
    preferred: Option<unsafe extern "C" fn(Widget, *mut Requisition, *mut Requisition)>,
    scale: Option<unsafe extern "C" fn(Widget) -> c_int>,
    resize: unsafe extern "C" fn(Widget, c_int, c_int),
    pending: unsafe extern "C" fn() -> c_int,
    iterate: unsafe extern "C" fn(c_int) -> c_int,
    flush: unsafe extern "C" fn(),
    ref_sink: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    unref: unsafe extern "C" fn(*mut c_void),
}

impl Functions {
    fn load(version: Version) -> Option<Self> {
        let name = match version {
            Version::Two => "libgtk-x11-2.0.so.0",
            Version::Three => "libgtk-3.so.0",
        };
        // SAFETY: GTK ist eine Bibliothek des Systems, ihr Laden hat keine Bedingungen. Namen und
        // Formen stehen in den Kopfdateien. GDK und GObject lädt GTK selbst mit, `dlsym` findet
        // deren Funktionen über dieselbe Bibliothek.
        unsafe {
            let library = Library::open(Some(name), RTLD_NOW | RTLD_LOCAL).ok()?;
            macro_rules! get {
                ($name:literal) => {
                    library
                        .get(concat!($name, "\0").as_bytes())
                        .ok()
                        .map(|f| *f)
                };
            }
            let functions = Self {
                init_check: get!("gtk_init_check")?,
                disable_setlocale: get!("gtk_disable_setlocale")?,
                allow_backends: get!("gdk_set_allowed_backends"),
                plug_new: get!("gtk_plug_new")?,
                plug_id: get!("gtk_plug_get_id")?,
                add: get!("gtk_container_add")?,
                show_all: get!("gtk_widget_show_all")?,
                destroy: get!("gtk_widget_destroy")?,
                request: get!("gtk_widget_size_request"),
                preferred: get!("gtk_widget_get_preferred_size"),
                scale: get!("gtk_widget_get_scale_factor"),
                resize: get!("gtk_window_resize")?,
                pending: get!("gtk_events_pending")?,
                iterate: get!("gtk_main_iteration_do")?,
                flush: get!("gdk_flush")?,
                ref_sink: get!("g_object_ref_sink")?,
                unref: get!("g_object_unref")?,
            };
            // Nie entladen, GTK verträgt das nicht.
            std::mem::forget(library);
            Some(functions)
        }
    }

    fn get(version: Version) -> Option<&'static Self> {
        // Fehlt die eine Version, darf die andere noch zum Zug kommen.
        static TWO: OnceLock<Option<Functions>> = OnceLock::new();
        static THREE: OnceLock<Option<Functions>> = OnceLock::new();
        let loaded = match version {
            Version::Two => &TWO,
            Version::Three => &THREE,
        };
        loaded.get_or_init(|| Self::load(version)).as_ref()
    }
}

/// Ob GTK in dieser Version auf dem Rechner ist.
pub(crate) fn available(version: Version) -> bool {
    Functions::get(version).is_some()
}

/// Lässt GTK seine Ereignisse abarbeiten.
fn turn(gtk: &Functions) {
    let until = Instant::now() + TURN;
    // SAFETY: GTK ist gestartet, in seinem Thread.
    unsafe {
        while (gtk.pending)() != 0 && Instant::now() < until {
            (gtk.iterate)(0);
        }
    }
}

/// Startet GTK, einmal je Prozess.
fn start(gtk: &Functions) -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        // SAFETY: Vor jeder anderen Funktion von GTK, in dessen Thread. Null heißt, es gibt keine
        // Argumente.
        let started = unsafe {
            // Sonst schriebe und läse jedes Plugin im Prozess Zahlen mit Komma.
            (gtk.disable_setlocale)();
            if let Some(allow) = gtk.allow_backends {
                allow(c"x11".as_ptr());
            }
            (gtk.init_check)(std::ptr::null_mut(), std::ptr::null_mut()) != 0
        };
        // GDK beendet den Prozess bei einem Fehler des X Servers. Fallen von GDK
        // (`gdk_error_trap_push`) setzen ihre Behandlung selbst wieder ein.
        crate::x11_errors::survive();
        started
    })
}

/// Der Platz für eine Oberfläche im Fenster des Host Prozesses.
pub(crate) struct Plug {
    gtk: &'static Functions,
    plug: Widget,
    child: Widget,
    wanted: Requisition,
    /// GTK gehört einem Thread.
    _thread: PhantomData<*mut ()>,
}

impl Plug {
    /// Legt den Platz im X11 Fenster `parent` an, noch leer und unsichtbar.
    pub(crate) fn new(version: Version, parent: u32) -> Result<Self, String> {
        let gtk = Functions::get(version).ok_or("GTK fehlt")?;
        if !start(gtk) {
            return Err("GTK startet nicht".into());
        }
        // SAFETY: GTK ist gestartet. Das Fenster gibt es, der Server kennt seine Kennung.
        let plug = unsafe { (gtk.plug_new)(c_ulong::from(parent)) };
        if plug.is_null() {
            return Err("GTK Fenster nicht anlegbar".into());
        }
        // SAFETY: Ein gültiges Objekt. Der eigene Verweis hält es, auch wenn GTK es von sich aus
        // zerstört, bis `self` fällt.
        unsafe { (gtk.ref_sink)(plug) };
        Ok(Self {
            gtk,
            plug,
            child: std::ptr::null_mut(),
            wanted: Requisition::default(),
            _thread: PhantomData,
        })
    }

    /// Nimmt das Bedienelement der Oberfläche auf und liefert die Kennung des Fensters zum
    /// Einbetten samt der gewünschten Größe.
    ///
    /// # Safety
    ///
    /// `child` muss ein `GtkWidget` ohne Eltern sein, aus derselben Version von GTK.
    pub(crate) unsafe fn fill(&mut self, child: *mut c_void) -> (u32, GuiSize) {
        self.child = child;
        // SAFETY: Vertrag der Funktion. Der eigene Verweis hält das Bedienelement, bis die
        // Oberfläche aufgeräumt hat, siehe `release`.
        let id = unsafe {
            (self.gtk.ref_sink)(child);
            (self.gtk.add)(self.plug, child);
            (self.gtk.show_all)(self.plug);
            (self.gtk.plug_id)(self.plug)
        };
        let size = self.wish().unwrap_or(GuiSize {
            width: 1,
            height: 1,
        });
        turn(self.gtk);
        // SAFETY: GTK ist gestartet. Der Server muss das Fenster kennen, bevor es eine andere
        // Verbindung benutzt.
        unsafe { (self.gtk.flush)() };
        // X11 Kennungen haben höchstens 29 Bit.
        (id as u32, size)
    }

    fn scale(&self) -> u32 {
        // SAFETY: Das Fenster lebt, bis `self` fällt.
        let scale = self.gtk.scale.map_or(1, |f| unsafe { f(self.plug) });
        u32::try_from(scale).unwrap_or(1).max(1)
    }

    /// Die gewünschte Größe in Pixeln, wenn sie sich geändert hat.
    fn wish(&mut self) -> Option<GuiSize> {
        let mut wanted = Requisition::default();
        // SAFETY: Das Fenster lebt, der Platz für die Antwort auch. Null heißt, die kleinste Größe
        // ist egal.
        unsafe {
            if let Some(preferred) = self.gtk.preferred {
                preferred(self.plug, std::ptr::null_mut(), &mut wanted);
            } else if let Some(request) = self.gtk.request {
                request(self.plug, &mut wanted);
            }
        }
        if wanted == self.wanted {
            return None;
        }
        self.wanted = wanted;
        let scale = self.scale();
        let pixels = |v: c_int| u32::try_from(v).unwrap_or(1).max(1).saturating_mul(scale);
        let size = GuiSize {
            width: pixels(wanted.width),
            height: pixels(wanted.height),
        };
        self.resize(size);
        Some(size)
    }

    /// Lässt GTK arbeiten. Will die Oberfläche danach eine andere Größe, liefert es sie.
    pub(crate) fn idle(&mut self) -> Option<GuiSize> {
        turn(self.gtk);
        self.wish()
    }

    /// Füllt das Fenster des Host Prozesses, `size` in Pixeln.
    pub(crate) fn resize(&self, size: GuiSize) {
        let scale = self.scale();
        let points = |v: u32| c_int::try_from((v / scale).max(1)).unwrap_or(c_int::MAX);
        // SAFETY: Das Fenster lebt, die Größe ist größer als null.
        unsafe { (self.gtk.resize)(self.plug, points(size.width), points(size.height)) };
    }

    /// Zerstört das Bedienelement, bevor die Oberfläche aufräumt, wie beim Schließen eines Fensters
    /// aus GTK üblich. Der eigene Verweis hält seinen Speicher, bis `self` fällt.
    pub(crate) fn release(&mut self) {
        if !self.child.is_null() {
            // SAFETY: Das Bedienelement lebt durch den eigenen Verweis aus `fill`.
            unsafe { (self.gtk.destroy)(self.child) };
        }
    }
}

impl Drop for Plug {
    fn drop(&mut self) {
        self.release();
        // SAFETY: Beide leben durch die eigenen Verweise und werden danach nicht mehr benutzt.
        unsafe {
            (self.gtk.destroy)(self.plug);
            (self.gtk.unref)(self.plug);
            if !self.child.is_null() {
                (self.gtk.unref)(self.child);
            }
        }
        turn(self.gtk);
        // SAFETY: GTK ist gestartet. Danach darf das Fenster darum verschwinden.
        unsafe { (self.gtk.flush)() };
    }
}
