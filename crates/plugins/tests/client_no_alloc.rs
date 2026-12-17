//! `PluginAudio::process` läuft im Audio Thread und darf weder allokieren noch freigeben, auch
//! nicht bei verpasster Frist, besetztem Host oder totem Prozess. Ein zählender Allokator prüft
//! das je Thread, wie `crates/engine/tests/no_alloc.rs`: der Wächter Thread und der Testrahmen
//! allokieren in eigenen Threads.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Duration;

use common::*;
use rustdaw_plugins::client::{DryReason, PluginAudio, Processed};

struct Counting;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
    static FREES: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: Reicht jeden Aufruf unverändert an `System` weiter und zählt nur in einer
// thread-lokalen `Cell` ohne eigene Allokation.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.with(|a| a.set(a.get() + 1));
        // SAFETY: Vertrag von `GlobalAlloc::alloc`, unverändert weitergereicht.
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        FREES.with(|a| a.set(a.get() + 1));
        // SAFETY: `ptr` stammt aus `System.alloc` über diesen Allokator.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.with(|a| a.set(a.get() + 1));
        // SAFETY: `ptr` stammt aus `System.alloc` über diesen Allokator.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn counts() -> (usize, usize) {
    (ALLOCS.with(Cell::get), FREES.with(Cell::get))
}

/// Führt `f` aus und liefert, wie oft der aufrufende Thread dabei allokiert und freigegeben hat.
fn measured<T>(f: impl FnOnce() -> T) -> (T, (usize, usize)) {
    let before = counts();
    let out = f();
    let after = counts();
    (out, (after.0 - before.0, after.1 - before.1))
}

fn run(
    audio: &mut PluginAudio,
    l: &[f32],
    r: &[f32],
    ol: &mut [f32],
    or: &mut [f32],
    timeout: Duration,
) -> Processed {
    audio.process([l, r], [ol, or], timeout)
}

#[test]
#[ignore = "implemented in next commit"]
fn process_allocates_nothing_in_any_outcome() {
    let (mut control, mut audio) = start(GAIN_ID, 128);
    let (l, r) = ramp(128);
    let (mut ol, mut or) = (vec![0.0; 128], vec![0.0; 128]);
    let slack = Duration::from_secs(2);
    // Warmlauf.
    assert_eq!(
        run(&mut audio, &l, &r, &mut ol, &mut or, slack),
        Processed::Wet
    );

    let (wet, n) = measured(|| {
        (0..1000)
            .filter(|_| run(&mut audio, &l, &r, &mut ol, &mut or, slack) == Processed::Wet)
            .count()
    });
    assert_eq!(wet, 1000);
    assert_eq!(n, (0, 0), "nasse Blöcke");

    control.set_param(SLEEP, 100.0).unwrap();
    let ((missed, busy), n) = measured(|| {
        let short = Duration::from_millis(2);
        (
            run(&mut audio, &l, &r, &mut ol, &mut or, short),
            run(&mut audio, &l, &r, &mut ol, &mut or, short),
        )
    });
    assert_eq!(missed, Processed::Dry(DryReason::DeadlineMissed));
    assert_eq!(busy, Processed::Dry(DryReason::Busy));
    assert_eq!(n, (0, 0), "verpasste Frist");

    let pid = rustix::process::Pid::from_raw(control.pid() as i32).unwrap();
    rustix::process::kill_process(pid, rustix::process::Signal::KILL).unwrap();
    while !audio.is_dead() {
        std::thread::sleep(Duration::from_millis(1));
    }
    let (dead, n) = measured(|| run(&mut audio, &l, &r, &mut ol, &mut or, slack));
    assert_eq!(dead, Processed::Dry(DryReason::Dead));
    assert_eq!(n, (0, 0), "toter Prozess");
}
