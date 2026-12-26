//! Test Plugins für LV2, gebaut als `cdylib`. Die Beschreibung (Turtle) schreibt
//! `tests/common/mod.rs` zusammen mit dieser Bibliothek in ein Bündel.
//!
//! * `urn:arpeo:test:gain`: Stereo Effekt mit Regler, Sidechain, Latenz und Wiedergabe Position:
//!   Ausgang = Eingang mal Gain, dazu der Sidechain. Mit Gain 0 steht im Ausgang stattdessen
//!   ein Tausendstel des zuletzt gemeldeten Tempos, beim Rechnen für einen Export plus 1. Seine Oberfläche stellt beim Öffnen den Gain auf 0.5 und zählt in
//!   `ticks`, wie oft sie bedient wird.
//! * `urn:arpeo:test:synth`: Instrument, hält den Anschlag der letzten Note. Der Audio Eingang bleibt
//!   ungenutzt, wie bei Samplern, die aufnehmen können. Seine Oberfläche ist ein Bedienelement aus
//!   GTK 3 und spielt einmal eine Note, sobald es zu sehen ist. Danach
//!   läuft es einmal für [`DIALOG`] in einer eigenen Schleife, wie ein offener Dialog.
#![cfg(target_os = "linux")]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use libloading::os::unix::{Library, RTLD_NOW};
use lv2_sys::{
    LV2_Descriptor, LV2_Feature, LV2_Handle, LV2_URID_Map, LV2UI_Controller, LV2UI_Descriptor,
    LV2UI_Handle, LV2UI_Idle_Interface, LV2UI_Port_Map, LV2UI_Resize, LV2UI_Widget,
    LV2UI_Write_Function,
};

/// Gemeldete Latenz in Frames.
const LATENCY: f32 = 32.0;
const PORTS: usize = 11;
const DIALOG: Duration = Duration::from_millis(1500);

/// Feste Texte und Tabellen sind unveränderlich, die Zeiger darin gelten für immer.
struct Table<T>(T);
// SAFETY: Siehe oben, nichts darin wird je geschrieben.
unsafe impl<T> Sync for Table<T> {}

struct Plugin {
    ports: [*mut c_void; PORTS],
    midi: u32,
    position: u32,
    bpm_key: u32,
    bpm: f32,
    level: f32,
    bend: f32,
    modulation: f32,
}

/// Sucht die Daten eines Angebots des Hosts.
unsafe fn feature(mut list: *const *const LV2_Feature, uri: &CStr) -> *mut c_void {
    // SAFETY: Die Liste endet nach LV2 mit null, ihre Einträge sind gültig.
    unsafe {
        while let Some(f) = (*list).as_ref() {
            if CStr::from_ptr(f.URI) == uri {
                return f.data;
            }
            list = list.add(1);
        }
    }
    null_mut()
}

unsafe extern "C" fn instantiate(
    _: *const LV2_Descriptor,
    _: f64,
    _: *const c_char,
    features: *const *const LV2_Feature,
) -> LV2_Handle {
    // SAFETY: Der Host übergibt eine gültige Liste und die verlangte Abbildung.
    let map = |uri: &CStr| unsafe {
        let map = feature(features, c"http://lv2plug.in/ns/ext/urid#map").cast::<LV2_URID_Map>();
        ((*map).map.unwrap())((*map).handle, uri.as_ptr())
    };
    Box::into_raw(Box::new(Plugin {
        ports: [null_mut(); PORTS],
        midi: map(c"http://lv2plug.in/ns/ext/midi#MidiEvent"),
        position: map(c"http://lv2plug.in/ns/ext/time#Position"),
        bpm_key: map(c"http://lv2plug.in/ns/ext/time#beatsPerMinute"),
        bpm: 0.0,
        level: 0.0,
        bend: 1.0,
        modulation: 0.0,
    }))
    .cast()
}

unsafe extern "C" fn connect(handle: LV2_Handle, port: u32, data: *mut c_void) {
    // SAFETY: Griff aus `instantiate`, der Host nennt nur beschriebene Anschlüsse.
    unsafe { (&mut (*handle.cast::<Plugin>()).ports)[port as usize] = data };
}

unsafe extern "C" fn cleanup(handle: LV2_Handle) {
    // SAFETY: Griff aus `instantiate`, danach unbenutzt.
    drop(unsafe { Box::from_raw(handle.cast::<Plugin>()) });
}

/// Liest die Ereignisse einer Folge: Frame, Art, Inhalt.
unsafe fn events(sequence: *const c_void, mut each: impl FnMut(i64, u32, &[u8])) {
    let base = sequence.cast::<u8>();
    // SAFETY: Aufbau einer `LV2_Atom_Sequence`: Kopf (Größe, Art), Einheit, dann Ereignisse zu
    // Zeit, Größe, Art und Inhalt, auf acht Bytes aufgefüllt.
    unsafe {
        let end = 8 + base.cast::<u32>().read() as usize;
        let mut at = 16;
        while at + 16 <= end {
            let event = base.add(at);
            let size = event.add(8).cast::<u32>().read() as usize;
            let kind = event.add(12).cast::<u32>().read();
            let body = std::slice::from_raw_parts(event.add(16), size);
            each(event.cast::<i64>().read(), kind, body);
            at += 16 + size.next_multiple_of(8);
        }
    }
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap())
}

unsafe extern "C" fn run_gain(handle: LV2_Handle, frames: u32) {
    // SAFETY: Griff aus `instantiate`. Der Host hat alle Anschlüsse verbunden, Audio mit `frames`
    // Werten, Regler mit einem, wie `common::LV2_TTL` sie beschreibt.
    unsafe {
        let this = &mut *handle.cast::<Plugin>();
        let (position, bpm_key) = (this.position, this.bpm_key);
        let mut bpm = this.bpm;
        events(this.ports[7], |_, _, body| {
            if body.len() < 8 || word(body, 4) != position {
                return;
            }
            let mut at = 8;
            while at + 16 <= body.len() {
                if word(body, at) == bpm_key {
                    bpm = f32::from_bits(word(body, at + 16));
                }
                at += 16 + (word(body, at + 8) as usize).next_multiple_of(8);
            }
        });
        this.bpm = bpm;
        let offline = *this.ports[9].cast::<f32>();
        let gain = *this.ports[5].cast::<f32>();
        // Der Sidechain steht absichtlich zwischen den beiden Eingängen.
        let side = this.ports[1].cast::<f32>();
        for (input, output) in [(0, 3), (2, 4)] {
            let input = this.ports[input].cast::<f32>();
            let output = this.ports[output].cast::<f32>();
            for i in 0..frames as usize {
                *output.add(i) = if gain == 0.0 {
                    bpm / 1000.0 + offline
                } else {
                    *input.add(i) * gain + *side.add(i)
                };
            }
        }
        // Der weitere Ausgang: links umgekehrt.
        let (left, extra) = (this.ports[3].cast::<f32>(), this.ports[10].cast::<f32>());
        for i in 0..frames as usize {
            *extra.add(i) = -*left.add(i);
        }
        *this.ports[6].cast::<f32>() = LATENCY;
    }
}

unsafe extern "C" fn run_synth(handle: LV2_Handle, frames: u32) {
    // SAFETY: Wie bei `run_gain`, mit den Anschlüssen des Instruments.
    unsafe {
        let this = &mut *handle.cast::<Plugin>();
        let out = std::slice::from_raw_parts_mut(this.ports[1].cast::<f32>(), frames as usize);
        let midi = this.midi;
        let mut level = this.level;
        let (mut bend, mut modulation) = (this.bend, this.modulation);
        let mut done = 0;
        events(this.ports[0], |time, kind, body| {
            if kind != midi || body.len() < 2 {
                return;
            }
            let time = (time as usize).min(out.len());
            out[done..time].fill(level * bend + modulation);
            done = time;
            match *body {
                [0x90, _, velocity] => level = f32::from(velocity) / 127.0,
                [0x80, ..] => level = 0.0,
                [0xe0, low, high] => {
                    bend = f32::from(u16::from(high) << 7 | u16::from(low)) / 8192.0;
                }
                [0xb0, 1, value] => modulation = f32::from(value) / 127.0,
                // Druck hat nur ein Datenbyte.
                [0xd0, value] => modulation = -f32::from(value) / 127.0,
                _ => {}
            }
        });
        out[done..].fill(level * bend + modulation);
        this.level = level;
        (this.bend, this.modulation) = (bend, modulation);
    }
}

const fn plugin(uri: &'static CStr, run: unsafe extern "C" fn(LV2_Handle, u32)) -> LV2_Descriptor {
    LV2_Descriptor {
        URI: uri.as_ptr(),
        instantiate: Some(instantiate),
        connect_port: Some(connect),
        activate: None,
        run: Some(run),
        deactivate: None,
        cleanup: Some(cleanup),
        extension_data: None,
    }
}

static PLUGINS: Table<[LV2_Descriptor; 4]> = Table([
    plugin(c"urn:arpeo:test:gain", run_gain),
    plugin(c"urn:arpeo:test:synth", run_synth),
    plugin(c"urn:arpeo:test:gain-group", run_gain),
    plugin(c"urn:arpeo:test:gain-name", run_gain),
]);

#[unsafe(no_mangle)]
pub extern "C" fn lv2_descriptor(index: u32) -> *const LV2_Descriptor {
    PLUGINS.0.get(index as usize).map_or(null(), |d| d)
}

struct Window {
    write: LV2UI_Write_Function,
    controller: LV2UI_Controller,
    ticks_port: u32,
    ticks: f32,
}

impl Window {
    fn set(&self, port: u32, value: f32) {
        // SAFETY: Protokoll 0 ist ein `float`, Griff und Funktion kommen vom Host.
        unsafe {
            (self.write.unwrap())(self.controller, port, 4, 0, (&raw const value).cast());
        }
    }
}

unsafe extern "C" fn ui_instantiate(
    _: *const LV2UI_Descriptor,
    _: *const c_char,
    _: *const c_char,
    write: LV2UI_Write_Function,
    controller: LV2UI_Controller,
    _: *mut LV2UI_Widget,
    features: *const *const LV2_Feature,
) -> LV2UI_Handle {
    // SAFETY: Der Host bietet beides an, mit der Form der Spezifikation.
    unsafe {
        let ports = feature(features, c"http://lv2plug.in/ns/extensions/ui#portMap");
        let ports = &*ports.cast::<LV2UI_Port_Map>();
        let port = |symbol: &CStr| (ports.port_index.unwrap())(ports.handle, symbol.as_ptr());
        let resize = feature(features, c"http://lv2plug.in/ns/extensions/ui#resize");
        let resize = &*resize.cast::<LV2UI_Resize>();
        if feature(features, c"http://lv2plug.in/ns/extensions/ui#parent").is_null()
            || port(c"gibtsnicht") != u32::MAX
            || port(c"ctl") != 7
            || (resize.ui_resize.unwrap())(resize.handle, 320, 200) != 0
        {
            return null_mut();
        }
        let window = Window {
            write,
            controller,
            ticks_port: port(c"ticks"),
            ticks: 0.0,
        };
        window.set(port(c"gain"), 0.5);
        Box::into_raw(Box::new(window)).cast()
    }
}

unsafe extern "C" fn ui_cleanup(handle: LV2UI_Handle) {
    // SAFETY: Griff aus `ui_instantiate`, danach unbenutzt.
    drop(unsafe { Box::from_raw(handle.cast::<Window>()) });
}

unsafe extern "C" fn ui_idle(handle: LV2UI_Handle) -> c_int {
    // SAFETY: Griff aus `ui_instantiate`.
    let window = unsafe { &mut *handle.cast::<Window>() };
    window.ticks += 1.0;
    window.set(window.ticks_port, window.ticks);
    0
}

unsafe extern "C" fn ui_extension(uri: *const c_char) -> *const c_void {
    static IDLE: LV2UI_Idle_Interface = LV2UI_Idle_Interface {
        idle: Some(ui_idle),
    };
    // SAFETY: Der Host übergibt einen gültigen Text.
    if unsafe { CStr::from_ptr(uri) } == c"http://lv2plug.in/ns/extensions/ui#idleInterface" {
        return (&raw const IDLE).cast();
    }
    null()
}

static UI: Table<LV2UI_Descriptor> = Table(LV2UI_Descriptor {
    URI: c"urn:arpeo:test:gain#ui".as_ptr(),
    instantiate: Some(ui_instantiate),
    cleanup: Some(ui_cleanup),
    port_event: None,
    extension_data: Some(ui_extension),
});

/// Die Oberfläche aus GTK 3, das der Host schon geladen und gestartet hat.
struct Label {
    write: LV2UI_Write_Function,
    controller: LV2UI_Controller,
    widget: *mut c_void,
    mapped: unsafe extern "C" fn(*mut c_void) -> c_int,
    iterate: unsafe extern "C" fn(c_int) -> c_int,
    transfer: u32,
    midi: u32,
    played: bool,
}

unsafe extern "C" fn label_instantiate(
    _: *const LV2UI_Descriptor,
    _: *const c_char,
    _: *const c_char,
    write: LV2UI_Write_Function,
    controller: LV2UI_Controller,
    widget: *mut LV2UI_Widget,
    features: *const *const LV2_Feature,
) -> LV2UI_Handle {
    // SAFETY: Namen und Formen stehen in den Kopfdateien von GTK 3, der Host hat es gestartet.
    unsafe {
        if !feature(features, c"http://lv2plug.in/ns/extensions/ui#parent").is_null() {
            return null_mut();
        }
        let gtk = Library::open(Some("libgtk-3.so.0"), RTLD_NOW).unwrap();
        type New = unsafe extern "C" fn(*const c_char) -> *mut c_void;
        type Request = unsafe extern "C" fn(*mut c_void, c_int, c_int);
        let new = *gtk.get::<New>(b"gtk_label_new\0").unwrap();
        let request = *gtk
            .get::<Request>(b"gtk_widget_set_size_request\0")
            .unwrap();
        let mapped = *gtk.get(b"gtk_widget_get_mapped\0").unwrap();
        let iterate = *gtk.get(b"gtk_main_iteration_do\0").unwrap();
        std::mem::forget(gtk);
        let label = new(c"Arpeo".as_ptr());
        request(label, 300, 120);
        *widget = label;
        let map = &*feature(features, c"http://lv2plug.in/ns/ext/urid#map").cast::<LV2_URID_Map>();
        let urid = |uri: &CStr| (map.map.unwrap())(map.handle, uri.as_ptr());
        Box::into_raw(Box::new(Label {
            write,
            controller,
            widget: label,
            mapped,
            iterate,
            transfer: urid(c"http://lv2plug.in/ns/ext/atom#eventTransfer"),
            midi: urid(c"http://lv2plug.in/ns/ext/midi#MidiEvent"),
            played: false,
        }))
        .cast()
    }
}

unsafe extern "C" fn label_cleanup(handle: LV2UI_Handle) {
    // SAFETY: Griff aus `label_instantiate`, danach unbenutzt.
    drop(unsafe { Box::from_raw(handle.cast::<Label>()) });
}

unsafe extern "C" fn label_idle(handle: LV2UI_Handle) -> c_int {
    // SAFETY: Griff aus `label_instantiate`, das Bedienelement lebt so lange wie die Oberfläche. Das
    // Ereignis ist ein Atom mit Kopf aus Länge und Art.
    unsafe {
        let label = &mut *handle.cast::<Label>();
        if !label.played && (label.mapped)(label.widget) != 0 {
            label.played = true;
            let note = [3, label.midi, u32::from_ne_bytes([0x90, 60, 127, 0])];
            let note = (&raw const note).cast();
            (label.write.unwrap())(label.controller, 0, 11, label.transfer, note);
            let end = Instant::now() + DIALOG;
            while Instant::now() < end {
                (label.iterate)(0);
                std::thread::sleep(Duration::from_millis(5));
            }
            // Das Bedienelement muss noch in seinem Fenster stecken.
            if (label.mapped)(label.widget) == 0 {
                std::process::abort();
            }
        }
    }
    0
}

unsafe extern "C" fn label_extension(uri: *const c_char) -> *const c_void {
    static IDLE: LV2UI_Idle_Interface = LV2UI_Idle_Interface {
        idle: Some(label_idle),
    };
    // SAFETY: Der Host übergibt einen gültigen Text.
    if unsafe { CStr::from_ptr(uri) } == c"http://lv2plug.in/ns/extensions/ui#idleInterface" {
        return (&raw const IDLE).cast();
    }
    null()
}

static LABEL: Table<LV2UI_Descriptor> = Table(LV2UI_Descriptor {
    URI: c"urn:arpeo:test:synth#ui".as_ptr(),
    instantiate: Some(label_instantiate),
    cleanup: Some(label_cleanup),
    port_event: None,
    extension_data: Some(label_extension),
});

#[unsafe(no_mangle)]
pub extern "C" fn lv2ui_descriptor(index: u32) -> *const LV2UI_Descriptor {
    match index {
        0 => &UI.0,
        1 => &LABEL.0,
        _ => null(),
    }
}
