//! Echtzeit Priorität für den Audio Callback Thread, ohne dass der Callback dafür etwas tut,
//! das im Audio Thread verboten ist.
//!
//! cpal erzeugt den Thread des Callbacks selbst. Der Callback liest beim ersten Aufruf nur die
//! Kennung seines Threads (Systemaufrufe, keine Allokation, keine Sperre) und legt sie in einem
//! vorab angelegten [`Slot`] aus Atomics ab ([`Publisher::tick`]). Ein Kontroll Thread wartet
//! darauf und befördert den Callback Thread von außen über rtkit (D-Bus), siehe
//! [`await_and_promote`]. Das D-Bus Gespräch läuft also nie im Audio Thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32};
use std::time::Duration;

/// Größe der Thread Kennung von `audio_thread_priority` in Bytes.
pub const INFO_BYTES: usize = 32;

/// Die Kennung eines Threads, als Bytes.
pub type Info = [u8; INFO_BYTES];

// Stub, die Felder werden im nächsten Commit gelesen.
#[allow(dead_code)]
/// Ablage vom Callback zum Kontroll Thread. Wird vor dem Stream angelegt.
pub struct Slot {
    ready: AtomicBool,
    frames: AtomicU32,
    info: [AtomicU8; INFO_BYTES],
}

impl Slot {
    /// Leerer Slot.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            ready: AtomicBool::new(false),
            frames: AtomicU32::new(0),
            info: std::array::from_fn(|_| AtomicU8::new(0)),
        })
    }
}

/// Befördert einen anderen Thread. Austauschbar, damit die Logik ohne D-Bus testbar ist.
pub trait Promoter: Send {
    /// Hebt den Thread mit dieser Kennung auf Echtzeit. `Err` trägt den Grund.
    fn promote(&mut self, info: Info, sample_rate: u32, frames: u32) -> Result<(), String>;
}

/// Die Seite des Callbacks. `capture` liest die Kennung des aktuellen Threads.
pub struct Publisher<C: FnMut() -> Option<Info>> {
    slot: Arc<Slot>,
    capture: C,
    done: bool,
}

impl<C: FnMut() -> Option<Info>> Publisher<C> {
    /// Verbindet `capture` mit dem Slot.
    pub fn new(slot: Arc<Slot>, capture: C) -> Self {
        Self {
            slot,
            capture,
            done: false,
        }
    }

    /// Im Callback aufrufen. Nur der erste Aufruf tut etwas.
    pub fn tick(&mut self, _frames: u32) {
        let _ = (&self.slot, &mut self.capture, self.done);
    }
}

/// Kontroll Thread: wartet, bis der Callback seine Kennung abgelegt hat, und befördert ihn.
/// `None`, wenn der Callback verschwand, ohne etwas abzulegen.
pub fn await_and_promote<P: Promoter>(
    _slot: &Arc<Slot>,
    _promoter: &mut P,
    _sample_rate: u32,
    _poll: Duration,
) -> Option<Result<(), String>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<(Info, u32, u32)>>>,
        fail: bool,
    }

    impl Promoter for Fake {
        fn promote(&mut self, info: Info, rate: u32, frames: u32) -> Result<(), String> {
            self.calls.lock().unwrap().push((info, rate, frames));
            if self.fail {
                Err("kein rtkit".into())
            } else {
                Ok(())
            }
        }
    }

    const POLL: Duration = Duration::from_millis(1);

    #[test]
    fn the_callback_side_only_publishes_and_never_promotes() {
        let slot = Slot::new();
        let captures = Arc::new(Mutex::new(0));
        let c = captures.clone();
        let mut p = Publisher::new(slot.clone(), move || {
            *c.lock().unwrap() += 1;
            Some([7; INFO_BYTES])
        });
        for _ in 0..5 {
            p.tick(256);
        }
        assert_eq!(*captures.lock().unwrap(), 1);
        let fake = Fake::default();
        assert!(fake.calls.lock().unwrap().is_empty());
        drop(p);
        let mut fake = fake;
        let got = await_and_promote(&slot, &mut fake, 48000, POLL);
        assert_eq!(got, Some(Ok(())));
        assert_eq!(
            *fake.calls.lock().unwrap(),
            vec![([7; INFO_BYTES], 48000, 256)]
        );
    }

    #[test]
    fn the_control_side_promotes_once_the_callback_published() {
        let slot = Slot::new();
        let mut p = Publisher::new(slot.clone(), || Some([3; INFO_BYTES]));
        let calls;
        let handle = {
            let slot = slot.clone();
            let fake = Fake::default();
            calls = fake.calls.clone();
            std::thread::spawn(move || {
                let mut fake = fake;
                await_and_promote(&slot, &mut fake, 44100, POLL)
            })
        };
        std::thread::sleep(Duration::from_millis(20));
        assert!(calls.lock().unwrap().is_empty());
        p.tick(128);
        assert_eq!(handle.join().unwrap(), Some(Ok(())));
        assert_eq!(*calls.lock().unwrap(), vec![([3; INFO_BYTES], 44100, 128)]);
    }

    #[test]
    fn a_failure_is_returned_and_not_retried() {
        let slot = Slot::new();
        let mut p = Publisher::new(slot.clone(), || Some([1; INFO_BYTES]));
        p.tick(64);
        let mut fake = Fake {
            fail: true,
            ..Fake::default()
        };
        let got = await_and_promote(&slot, &mut fake, 48000, POLL);
        assert_eq!(got, Some(Err("kein rtkit".to_owned())));
        assert_eq!(fake.calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn a_failed_capture_publishes_nothing_and_is_not_retried() {
        let slot = Slot::new();
        let n = Arc::new(Mutex::new(0));
        let c = n.clone();
        let mut p = Publisher::new(slot.clone(), move || {
            *c.lock().unwrap() += 1;
            None
        });
        p.tick(64);
        p.tick(64);
        assert_eq!(*n.lock().unwrap(), 1);
        drop(p);
        let mut fake = Fake::default();
        assert_eq!(await_and_promote(&slot, &mut fake, 48000, POLL), None);
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn the_control_side_ends_when_the_callback_is_gone() {
        let slot = Slot::new();
        let p = Publisher::new(slot.clone(), || Some([0; INFO_BYTES]));
        drop(p);
        let mut fake = Fake::default();
        assert_eq!(await_and_promote(&slot, &mut fake, 48000, POLL), None);
    }
}
