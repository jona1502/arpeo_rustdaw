//! `render` darf im Audio Thread nicht allokieren. Ein zaehlender Allokator prueft das.

use rustdaw_engine::{Command, demo_engine};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;

static ALLOCS: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.fetch_add(1, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Counting = Counting;

/// Die Tests teilen den Zaehler, sie laufen deshalb nacheinander.
static SERIAL: Mutex<()> = Mutex::new(());

#[test]
fn render_with_commands_does_not_allocate() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut engine, mut tx) = demo_engine(48_000.0);
    let mut buf = vec![0.0f32; 2 * 512];
    // Warmlauf, falls beim ersten Aufruf etwas lazy angelegt wird.
    engine.render(&mut buf);

    tx.send(Command::Play).unwrap();
    tx.send(Command::SetBpm(140.0)).unwrap();
    tx.send(Command::ToggleStep { track: 0, step: 1 }).unwrap();
    let before = ALLOCS.load(Ordering::Relaxed);
    for _ in 0..200 {
        engine.render(&mut buf);
    }
    assert_eq!(ALLOCS.load(Ordering::Relaxed), before);
}

#[test]
fn render_with_firing_steps_does_not_allocate() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Alle Steps aktiv, schnelles Tempo, Blockgroessen unter und ueber dem internen Stueck.
    let (mut engine, mut tx) = demo_engine(48_000.0);
    tx.send(Command::SetBpm(400.0)).unwrap();
    for track in 0..3 {
        for step in 0..16 {
            tx.send(Command::SetStep {
                track,
                step,
                on: true,
            })
            .unwrap();
        }
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let before = ALLOCS.load(Ordering::Relaxed);
    for _ in 0..400 {
        engine.render(&mut small);
        engine.render(&mut large);
    }
    assert_eq!(ALLOCS.load(Ordering::Relaxed), before);
}

#[test]
#[ignore = "implemented in next commit"]
fn render_with_swing_does_not_allocate() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Alle Steps aktiv, volles Swing, langsames und schnelles Tempo, Versatz ueber Stuecke hinweg.
    let (mut engine, mut tx) = demo_engine(48_000.0);
    tx.send(Command::SetSwing(1.0)).unwrap();
    for track in 0..3 {
        for step in 0..16 {
            tx.send(Command::SetStep {
                track,
                step,
                on: true,
            })
            .unwrap();
        }
    }
    tx.send(Command::Play).unwrap();
    let mut small = vec![0.0f32; 2 * 37];
    let mut large = vec![0.0f32; 2 * 1500];
    engine.render(&mut small);
    let before = ALLOCS.load(Ordering::Relaxed);
    for i in 0..400 {
        if i == 200 {
            tx.send(Command::SetBpm(30.0)).unwrap();
        }
        engine.render(&mut small);
        engine.render(&mut large);
    }
    assert_eq!(ALLOCS.load(Ordering::Relaxed), before);
}
