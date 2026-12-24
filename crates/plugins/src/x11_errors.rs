//! Fehler des X Servers sollen den Host Prozess nicht beenden.
//!
//! Von sich aus ruft Xlib bei jedem Fehler `exit`. Plugins machen im Fenster gern Kleinigkeiten
//! falsch, etwa ein Bild in alter Größe nach dem Vergrößern. Das darf nicht den Klang kosten.

use std::ffi::{c_int, c_uchar, c_ulong, c_void};
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};

use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};

/// `XErrorEvent` aus `Xlib.h`.
#[repr(C)]
struct ErrorEvent {
    kind: c_int,
    display: *mut c_void,
    resource: c_ulong,
    serial: c_ulong,
    error: c_uchar,
    request: c_uchar,
    minor: c_uchar,
}

type Handler = unsafe extern "C" fn(*mut c_void, *mut ErrorEvent) -> c_int;

/// Ersetzt die Behandlung einmal je Prozess. Ohne Xlib auf dem Rechner gibt es nichts zu tun.
/// Setzt ein Plugin danach eine eigene, gilt die.
pub(crate) fn survive() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: Xlib ist eine Bibliothek des Systems, ihr Laden hat keine Bedingungen. Name und
        // Form von `XSetErrorHandler` stehen in `Xlib.h`, `log` hat die verlangte Form.
        unsafe {
            let Ok(library) = Library::open(Some("libX11.so.6"), RTLD_NOW | RTLD_LOCAL) else {
                return;
            };
            type Set = unsafe extern "C" fn(Option<Handler>) -> Option<Handler>;
            if let Ok(set) = library.get::<Set>(b"XSetErrorHandler\0") {
                set(Some(log));
            }
            // Bleibt geladen, sonst verlöre Xlib die Einstellung wieder.
            std::mem::forget(library);
        }
    });
}

unsafe extern "C" fn log(_display: *mut c_void, event: *mut ErrorEvent) -> c_int {
    // SAFETY: Xlib übergibt ein gültiges Ereignis, es lebt während des Aufrufs.
    if let Some(event) = unsafe { event.as_ref() } {
        // Manche Baukästen lösen denselben Fehler bei jedem Bild aus, einmal melden genügt.
        static SEEN: [AtomicU32; 32] = [const { AtomicU32::new(0) }; 32];
        if !is_new(
            &SEEN,
            u32::from_be_bytes([0, event.error, event.request, event.minor]),
        ) {
            return 0;
        }
        eprintln!(
            "Plugin: X11 Fehler {} bei Anfrage {}.{}",
            event.error, event.request, event.minor
        );
    }
    0
}

/// Merkt sich `code` und sagt, ob er neu ist. Ist kein Platz mehr, gilt nichts mehr als neu. 0 steht
/// für einen freien Platz und ist kein Fehler.
fn is_new(seen: &[AtomicU32], code: u32) -> bool {
    for slot in seen {
        match slot.compare_exchange(0, code, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return true,
            Err(known) if known == code => return false,
            Err(_) => {}
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternating_errors_are_reported_once_each() {
        let seen = [const { AtomicU32::new(0) }; 2];
        let got = [3, 5, 3, 5, 7, 3].map(|code| is_new(&seen, code));
        assert_eq!(got, [true, true, false, false, false, false]);
    }
}
