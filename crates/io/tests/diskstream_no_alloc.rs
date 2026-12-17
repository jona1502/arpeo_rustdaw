//! Die Leseseite des Datenstroms darf im Audio Thread nicht allokieren.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::{Duration, Instant};

use rustdaw_io::DiskStream;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCS.try_with(|a| a.set(a.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let _ = ALLOCS.try_with(|a| a.set(a.get() + 1));
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn reader_does_not_allocate() {
    let path =
        std::env::temp_dir().join(format!("rustdaw-diskstream-na-{}.wav", std::process::id()));
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(&path, spec).unwrap();
    for i in 0..40_000 {
        w.write_sample((i % 100) as f32 / 100.0).unwrap();
        w.write_sample(0.5).unwrap();
    }
    w.finalize().unwrap();

    let (stream, mut reader) = DiskStream::open(&path, 0.1).unwrap();
    let mut buf = [0.0f32; 512];
    let end = Instant::now() + Duration::from_secs(10);
    let mut total = 0;
    let mut sought = false;
    let before = ALLOCS.with(Cell::get);
    while total < 20_000 && Instant::now() < end {
        total += reader.read(&mut buf);
        if total >= 5_000 && !sought {
            sought = true;
            stream.seek(1_000);
        }
    }
    let after = ALLOCS.with(Cell::get);
    assert!(total >= 20_000);
    assert_eq!(before, after);
    drop(stream);
    std::fs::remove_file(path).ok();
}
