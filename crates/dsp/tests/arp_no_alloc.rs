//! `Arpeggiator::process` darf nicht allokieren. Ein zaehlender Allokator prueft das, je Thread
//! gezaehlt (der Testrahmen allokiert in eigenen Threads).

use rustdaw_dsp::arp::{ArpEvent, ArpKind, ArpMode, ArpParams, ArpRate, Arpeggiator};
use std::alloc::{GlobalAlloc, Layout, System};

struct Counting;

thread_local! {
    static ALLOCS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static FREES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.with(|a| a.set(a.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        FREES.with(|a| a.set(a.get() + 1));
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCS.with(|a| a.set(a.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Counting = Counting;

fn counts() -> (usize, usize) {
    (
        ALLOCS.with(std::cell::Cell::get),
        FREES.with(std::cell::Cell::get),
    )
}

#[test]
fn process_does_not_allocate_or_free() {
    let mut arp = Arpeggiator::new(48_000.0);
    let mut out = [ArpEvent {
        offset: 0,
        kind: ArpKind::NoteOff { note: 0 },
    }; 512];
    let modes = [
        ArpMode::Up,
        ArpMode::Down,
        ArpMode::UpDown,
        ArpMode::DownUp,
        ArpMode::Random,
        ArpMode::AsPlayed,
        ArpMode::Chord,
    ];
    let mut pos = 0.0f64;
    // Warmlauf.
    arp.process(&[], 64, 120.0, pos, &mut out);
    let before = counts();
    for round in 0..400usize {
        let mode = modes[round % modes.len()];
        arp.set_params(&ArpParams {
            mode,
            rate: if round % 2 == 0 {
                ArpRate::ThirtySecondTriplet
            } else {
                ArpRate::Eighth
            },
            octaves: 1 + (round % 4) as u8,
            gate_pct: 60.0,
            swing_pct: 50.0,
            latch: round % 5 == 0,
        });
        let key = 40 + (round % 30) as u8;
        let input = [
            ArpEvent {
                offset: 3,
                kind: ArpKind::NoteOn {
                    note: key,
                    velocity: 0.7,
                },
            },
            ArpEvent {
                offset: 40,
                kind: ArpKind::NoteOn {
                    note: key + 4,
                    velocity: 0.7,
                },
            },
            ArpEvent {
                offset: 60,
                kind: ArpKind::NoteOff { note: key },
            },
        ];
        let len = if round % 2 == 0 { 37 } else { 1500 };
        arp.process(&input, len, 140.0, pos, &mut out);
        pos += len as f64 / (48_000.0 * 60.0 / 140.0);
        if round % 97 == 0 {
            arp.stop(&mut out);
        }
    }
    assert_eq!(counts(), before);
}
