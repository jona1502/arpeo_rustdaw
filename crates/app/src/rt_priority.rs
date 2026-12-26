//! Echtzeit Priorität für den Audio Callback Thread, ohne dass der Callback dafür etwas tut,
//! das im Audio Thread verboten ist.
//!
//! cpal erzeugt den Thread des Callbacks selbst. Der Callback liest beim ersten Aufruf nur die
//! Kennung seines Threads (Systemaufrufe, keine Allokation, keine Sperre) und legt sie in einem
//! vorab angelegten [`Slot`] aus Atomics ab ([`Publisher::tick`]). Ein Kontroll Thread wartet
//! darauf und befördert den Callback Thread von außen über rtkit (D-Bus), siehe
//! [`await_and_promote`]. Das D-Bus Gespräch läuft also nie im Audio Thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::time::Duration;

/// Größe der Thread Kennung von `audio_thread_priority` in Bytes.
pub const INFO_BYTES: usize = 32;

/// Die Kennung eines Threads, als Bytes.
pub type Info = [u8; INFO_BYTES];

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

    /// Im Callback aufrufen. Nur der erste Aufruf tut etwas: Kennung lesen und ablegen, ohne
    /// Allokation, Sperre oder Ausgabe. Danach ist es ein Vergleich eines bool.
    pub fn tick(&mut self, frames: u32) {
        if self.done {
            return;
        }
        self.done = true;
        if let Some(info) = (self.capture)() {
            self.slot.frames.store(frames, Ordering::Relaxed);
            for (dst, src) in self.slot.info.iter().zip(info) {
                dst.store(src, Ordering::Relaxed);
            }
            self.slot.ready.store(true, Ordering::Release);
        }
    }
}

/// Kontroll Thread: wartet, bis der Callback seine Kennung abgelegt hat, und befördert ihn.
/// `None`, wenn der Callback verschwand, ohne etwas abzulegen.
pub fn await_and_promote<P: Promoter>(
    slot: &Arc<Slot>,
    promoter: &mut P,
    sample_rate: u32,
    poll: Duration,
) -> Option<Result<(), String>> {
    loop {
        if slot.ready.load(Ordering::Acquire) {
            let info: Info = std::array::from_fn(|i| slot.info[i].load(Ordering::Relaxed));
            let frames = slot.frames.load(Ordering::Relaxed);
            return Some(promoter.promote(info, sample_rate, frames));
        }
        // Außer uns hält niemand mehr den Slot: der Callback ist weg.
        if Arc::strong_count(slot) == 1 {
            return None;
        }
        std::thread::sleep(poll);
    }
}

/// Kennung des aktuellen Threads über `audio_thread_priority`. Im Erfolgsfall nur
/// `gettid`, `getpid` und `pthread_getschedparam`, keine Allokation (Quelle der Crate
/// geprüft, der Fehlerpfad allokiert und wird bei uns nie erreicht, `None` genügt).
#[cfg(target_os = "linux")]
pub fn capture_current() -> Option<Info> {
    audio_thread_priority::get_current_thread_info()
        .ok()
        .map(audio_thread_priority::thread_info_serialize)
        .and_then(|b| <Info>::try_from(b.as_slice()).ok())
}

/// Anderswo gibt es keine Kennung, der Callback behält die Priorität, die cpal und das System ihm
/// geben.
#[cfg(not(target_os = "linux"))]
pub fn capture_current() -> Option<Info> {
    None
}

/// Beförderung über rtkit (D-Bus `org.freedesktop.RealtimeKit1`).
#[cfg(target_os = "linux")]
pub struct Rtkit;

#[cfg(target_os = "linux")]
impl Promoter for Rtkit {
    fn promote(&mut self, info: Info, sample_rate: u32, frames: u32) -> Result<(), String> {
        let info = audio_thread_priority::thread_info_deserialize(
            info.as_slice()
                .try_into()
                .map_err(|_| "Kennung hat falsche Größe".to_owned())?,
        );
        // Das Handle gibt die Beförderung beim Drop nicht zurück, der Thread endet mit dem
        // Stream, deshalb lassen wir es bewusst liegen.
        audio_thread_priority::promote_thread_to_real_time(info, frames, sample_rate)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Befördert den Thread `tid` des Kindprozesses `pid` (der Audio Thread eines Plugin Hosts), wie
/// [`Rtkit`]. Beide Kennungen sind die des Systems. Aufruf außerhalb des Audio Threads.
#[cfg(target_os = "linux")]
pub fn promote_other(pid: u32, tid: u32, sample_rate: u32, frames: u32) -> Result<(), String> {
    Rtkit.promote(foreign_info(pid, tid)?, sample_rate, frames)
}

/// Plugin Hosts gibt es bisher nur unter Linux.
#[cfg(not(target_os = "linux"))]
pub fn promote_other(_: u32, _: u32, _: u32, _: u32) -> Result<(), String> {
    Err("nur unter Linux".to_owned())
}

/// Die Kennung eines fremden Threads im Aufbau von `audio_thread_priority` (Quelle der Crate:
/// Thread, `pthread_t`, Prozess, dann Regel und Priorität vor der Beförderung). Die Felder nach
/// dem Prozess braucht nur das Zurücknehmen, das es hier nicht gibt.
#[cfg(target_os = "linux")]
fn foreign_info(pid: u32, tid: u32) -> Result<Info, String> {
    let mut info = capture_current().ok_or("keine Kennung")?;
    // `/proc/thread-self` ist ein Verweis auf `<pid>/task/<tid>`.
    let own: i64 = std::fs::read_link("/proc/thread-self")
        .ok()
        .and_then(|p| p.file_name()?.to_str()?.parse().ok())
        .ok_or("keine Kennung")?;
    // Passt der Aufbau nicht mehr zur Crate, wird nichts befördert statt das Falsche.
    if info[..8] != own.to_ne_bytes() || info[16..20] != std::process::id().to_ne_bytes() {
        return Err("unbekannter Aufbau der Kennung".to_owned());
    }
    info[..8].copy_from_slice(&i64::from(tid).to_ne_bytes());
    info[16..20].copy_from_slice(&pid.to_ne_bytes());
    Ok(info)
}

/// Baut die Callback Seite für einen neuen Stream und startet den Kontroll Thread, der
/// befördert und einen Fehler einmal ausgibt. Aufruf außerhalb des Audio Threads.
#[cfg_attr(
    not(target_os = "linux"),
    expect(unused_variables, reason = "nur rtkit fragt danach")
)]
pub fn guard(sample_rate: u32) -> Publisher<fn() -> Option<Info>> {
    let slot = Slot::new();
    #[cfg(target_os = "linux")]
    let control = slot.clone();
    #[cfg(target_os = "linux")]
    let _ = std::thread::Builder::new()
        .name("rtkit".into())
        .spawn(move || {
            let mut rtkit = Rtkit;
            if let Some(Err(why)) =
                await_and_promote(&control, &mut rtkit, sample_rate, Duration::from_millis(10))
            {
                eprintln!(
                    "arpeo: keine Echtzeit Priorität für den Audio Thread ({why}), läuft mit normaler Priorität"
                );
            }
        });
    Publisher::new(slot, capture_current as fn() -> Option<Info>)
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

    #[cfg(target_os = "linux")]
    #[test]
    fn a_foreign_thread_keeps_the_layout_of_the_crate() {
        let info = foreign_info(4711, 4712).expect("Aufbau bekannt");
        assert_eq!(info[..8], 4712i64.to_ne_bytes());
        assert_eq!(info[16..20], 4711u32.to_ne_bytes());
        assert_eq!(info[20..], capture_current().expect("Kennung")[20..]);
    }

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

#[cfg(all(test, target_os = "linux"))]
mod size_tests {
    #[test]
    fn info_size_matches_the_crate() {
        assert_eq!(
            std::mem::size_of::<audio_thread_priority::RtPriorityThreadInfo>(),
            super::INFO_BYTES
        );
    }
}
