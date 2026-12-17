//! Geteilter Speicher zwischen DAW und Plugin Prozess (ADR 0023, Stufe 2).
//!
//! Ein `memfd` mit festem Aufbau: ein Kopf aus atomaren Wörtern, danach die Eingangs und
//! Ausgangs Puffer, je Kanal `max_frames` Samples. Die DAW (Client) legt den Block an, setzt
//! den Kopf, versiegelt die Größe und gibt den Deskriptor an den Plugin Prozess weiter.
//!
//! Alles im Block ist atomar, auch die Samples (`f32` als Bits in `AtomicU32`). Der Plugin
//! Prozess ist fremd und kann jederzeit schreiben, auch nach einer verpassten Frist, während die
//! DAW schon den nächsten Block füllt. Mit atomaren Zugriffen ist das kein undefiniertes
//! Verhalten, nur unsinnige Zahlen, und die werden beim Lesen begrenzt. Auf x86 und ARM sind
//! `Relaxed` Lese und Schreibzugriffe gewöhnliche Befehle.
//!
//! Ablauf eines Blocks: der Client schreibt Eingang und `frames`, erhöht `request` (Release) und
//! weckt den Futex auf `request`. Der Host wartet auf diesem Futex, verarbeitet, schreibt den
//! Ausgang und `result`, setzt `done = request` (Release) und weckt den Futex auf `done`, auf dem
//! der Client mit Frist wartet.
//!
//! Die Größe des `memfd` ist versiegelt (`F_SEAL_SHRINK`, `F_SEAL_GROW`, `F_SEAL_SEAL`): ein
//! Plugin Prozess, der die Datei verkleinert, würde sonst beim nächsten Zugriff der DAW ein
//! `SIGBUS` auslösen.

use std::os::fd::{AsFd, OwnedFd};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use rustix::fs::{MemfdFlags, SealFlags};
use rustix::mm::{MapFlags, ProtFlags};

/// Kennung am Anfang des Blocks, `RDPH` als Little Endian.
pub const MAGIC: u32 = u32::from_le_bytes(*b"RDPH");
/// Version des Aufbaus. Eine Änderung am Kopf erhöht sie.
pub const VERSION: u32 = 1;
/// Höchstens so viele Kanäle je Richtung. Stufe 2 kennt nur Stereo.
pub const MAX_CHANNELS: u32 = 2;
/// Höchste Blockgröße in Frames.
pub const MAX_FRAMES: u32 = 8192;
/// Ausrichtung der Puffer, eine Cache Zeile.
const ALIGN: usize = 64;

/// Ergebnis eines Blocks im Wort `result`: verarbeitet.
pub const RESULT_OK: u32 = 1;
/// Ergebnis eines Blocks: das Plugin meldete einen Fehler.
pub const RESULT_PLUGIN_ERROR: u32 = 2;
/// Ergebnis eines Blocks: `frames` war ungültig.
pub const RESULT_BAD_BLOCK: u32 = 3;

/// Kopf des Blocks. Nur atomare Wörter, damit beide Prozesse ihn gleichzeitig ansehen dürfen.
#[repr(C)]
pub struct Header {
    /// [`MAGIC`].
    pub magic: AtomicU32,
    /// [`VERSION`].
    pub version: AtomicU32,
    /// Größe dieses Kopfes in Bytes.
    pub header_size: AtomicU32,
    /// Kanäle je Richtung.
    pub channels: AtomicU32,
    /// Frames je Kanal Puffer.
    pub max_frames: AtomicU32,
    /// Abstand des ersten Eingangs Puffers vom Anfang in Bytes.
    pub input_offset: AtomicU32,
    /// Abstand des ersten Ausgangs Puffers vom Anfang in Bytes.
    pub output_offset: AtomicU32,
    /// Gesamtgröße in Bytes.
    pub total_size: AtomicU32,
    /// Nummer des zuletzt angeforderten Blocks. Schreibt nur der Client, Futex für den Host.
    pub request: AtomicU32,
    /// Nummer des zuletzt fertigen Blocks. Schreibt nur der Host, Futex für den Client.
    pub done: AtomicU32,
    /// Frames im angeforderten Block.
    pub frames: AtomicU32,
    /// Ergebnis des zuletzt fertigen Blocks, `RESULT_*`.
    pub result: AtomicU32,
    /// Monotone Uhr in ns, als der Client den Block angefordert hat.
    pub request_ns: AtomicU64,
    /// Monotone Uhr in ns, als der Host für den Block aufgewacht ist. Nur zum Messen.
    pub woke_ns: AtomicU64,
}

/// Aufbau eines Blocks, berechnet aus Kanälen und Blockgröße.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    /// Kanäle je Richtung.
    pub channels: u32,
    /// Frames je Kanal Puffer.
    pub max_frames: u32,
    /// Abstand des ersten Eingangs Puffers in Bytes.
    pub input_offset: usize,
    /// Abstand des ersten Ausgangs Puffers in Bytes.
    pub output_offset: usize,
    /// Gesamtgröße in Bytes.
    pub total_size: usize,
}

const fn align_up(n: usize) -> usize {
    n.div_ceil(ALIGN) * ALIGN
}

impl Layout {
    /// Der Aufbau für `channels` Kanäle zu je `max_frames` Frames. `None`, wenn eine der Zahlen
    /// 0 ist oder über [`MAX_CHANNELS`] und [`MAX_FRAMES`] liegt.
    pub fn new(channels: u32, max_frames: u32) -> Option<Self> {
        if channels == 0 || channels > MAX_CHANNELS || max_frames == 0 || max_frames > MAX_FRAMES {
            return None;
        }
        let buffers = align_up(channels as usize * max_frames as usize * 4);
        let input_offset = align_up(size_of::<Header>());
        let output_offset = input_offset + buffers;
        Some(Self {
            channels,
            max_frames,
            input_offset,
            output_offset,
            total_size: output_offset + buffers,
        })
    }

    /// Liest den Aufbau aus einem fremden Kopf und prüft ihn gegen die Größe der Datei. Nur ein
    /// Kopf, der genau dem Aufbau aus [`Layout::new`] entspricht, wird angenommen.
    fn from_header(header: &Header, file_size: usize) -> Result<Self, String> {
        let get = |w: &AtomicU32| w.load(Ordering::Relaxed);
        if get(&header.magic) != MAGIC {
            return Err("falsche Kennung im geteilten Speicher".into());
        }
        if get(&header.version) != VERSION {
            return Err(format!(
                "Version {} im geteilten Speicher, erwartet {VERSION}",
                get(&header.version)
            ));
        }
        let layout = Self::new(get(&header.channels), get(&header.max_frames))
            .ok_or("ungültige Kanäle oder Blockgröße im geteilten Speicher")?;
        let matches = get(&header.header_size) as usize == size_of::<Header>()
            && get(&header.input_offset) as usize == layout.input_offset
            && get(&header.output_offset) as usize == layout.output_offset
            && get(&header.total_size) as usize == layout.total_size
            && layout.total_size <= file_size;
        if matches {
            Ok(layout)
        } else {
            Err("Größen im geteilten Speicher passen nicht zusammen".into())
        }
    }
}

/// Eine Abbildung des Blocks in diesen Prozess. Wird beim Drop freigegeben.
pub struct SharedBlock {
    ptr: NonNull<u8>,
    len: usize,
    layout: Layout,
}

// SAFETY: Auf den Block wird nur über atomare Typen zugegriffen (`Header`, `AtomicU32` Puffer),
// geteilte Referenzen aus mehreren Threads sind deshalb erlaubt. Der Zeiger bleibt bis zum Drop
// gültig.
unsafe impl Send for SharedBlock {}
// SAFETY: Siehe `Send`, alle Zugriffe über `&self` sind atomar.
unsafe impl Sync for SharedBlock {}

impl SharedBlock {
    /// Legt einen neuen Block an (Client Seite), setzt den Kopf und versiegelt die Größe.
    /// Liefert die Abbildung und den Deskriptor für den Plugin Prozess. Der Deskriptor ist
    /// `CLOEXEC`, wer ihn weitergibt, muss das für das Kind aufheben.
    pub fn create(channels: u32, max_frames: u32) -> Result<(Self, OwnedFd), String> {
        let layout = Layout::new(channels, max_frames)
            .ok_or_else(|| format!("{channels} Kanäle mit {max_frames} Frames nicht möglich"))?;
        let fd = rustix::fs::memfd_create(
            "rustdaw-plugin",
            MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
        )
        .map_err(|e| format!("memfd_create: {e}"))?;
        rustix::fs::ftruncate(&fd, layout.total_size as u64)
            .map_err(|e| format!("ftruncate: {e}"))?;
        rustix::fs::fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL)
            .map_err(|e| format!("Siegel: {e}"))?;
        let block = Self::map(&fd, layout.total_size, layout)?;
        let h = block.header();
        let set = |w: &AtomicU32, v: usize| w.store(v as u32, Ordering::Relaxed);
        set(&h.header_size, size_of::<Header>());
        set(&h.channels, layout.channels as usize);
        set(&h.max_frames, layout.max_frames as usize);
        set(&h.input_offset, layout.input_offset);
        set(&h.output_offset, layout.output_offset);
        set(&h.total_size, layout.total_size);
        h.version.store(VERSION, Ordering::Relaxed);
        h.magic.store(MAGIC, Ordering::Release);
        Ok((block, fd))
    }

    /// Bildet einen fremden Block ab (Host Seite) und prüft den Kopf gegen die Dateigröße.
    pub fn open(fd: impl AsFd) -> Result<Self, String> {
        let stat = rustix::fs::fstat(&fd).map_err(|e| format!("fstat: {e}"))?;
        let file_size = usize::try_from(stat.st_size).map_err(|_| "negative Dateigröße")?;
        if file_size < size_of::<Header>() {
            return Err("geteilter Speicher kleiner als der Kopf".into());
        }
        // Erst nur so weit abbilden, wie die Datei groß ist, dann den Kopf prüfen.
        let probe = Layout {
            channels: 0,
            max_frames: 0,
            input_offset: 0,
            output_offset: 0,
            total_size: file_size,
        };
        let mut block = Self::map(&fd, file_size, probe)?;
        block.layout = Layout::from_header(block.header(), file_size)?;
        Ok(block)
    }

    fn map(fd: impl AsFd, len: usize, layout: Layout) -> Result<Self, String> {
        // SAFETY: Neue Abbildung ohne festen Ort (`null`), der Kernel wählt eine freie Stelle,
        // es wird also kein bestehender Speicher überschrieben. `len` ist größer als 0 und die
        // Datei ist mindestens so groß (Client: gerade gesetzt und versiegelt, Host: aus
        // `fstat`). Der Zeiger wird nur über atomare Typen benutzt und im Drop freigegeben.
        let ptr = unsafe {
            rustix::mm::mmap(
                std::ptr::null_mut(),
                len,
                ProtFlags::READ | ProtFlags::WRITE,
                MapFlags::SHARED,
                fd,
                0,
            )
        }
        .map_err(|e| format!("mmap: {e}"))?;
        let ptr = NonNull::new(ptr.cast::<u8>()).ok_or("mmap lieferte null")?;
        Ok(Self { ptr, len, layout })
    }

    /// Der Aufbau dieses Blocks.
    pub fn layout(&self) -> Layout {
        self.layout
    }

    /// Der Kopf.
    pub fn header(&self) -> &Header {
        // SAFETY: Die Abbildung ist mindestens `size_of::<Header>()` groß (beim Anlegen gesetzt,
        // beim Öffnen geprüft), seitenausgerichtet und damit für `Header` ausgerichtet. `Header`
        // besteht nur aus atomaren Ganzzahlen, jedes Bitmuster ist gültig, und die Abbildung
        // lebt so lange wie `self`.
        unsafe { self.ptr.cast::<Header>().as_ref() }
    }

    /// Eingangs Puffer von Kanal `channel`, `max_frames` Samples als Bits. Leer, wenn es den
    /// Kanal nicht gibt.
    pub fn input(&self, channel: u32) -> &[AtomicU32] {
        self.buffer(self.layout.input_offset, channel)
    }

    /// Ausgangs Puffer von Kanal `channel`, `max_frames` Samples als Bits. Leer, wenn es den
    /// Kanal nicht gibt.
    pub fn output(&self, channel: u32) -> &[AtomicU32] {
        self.buffer(self.layout.output_offset, channel)
    }

    fn buffer(&self, base: usize, channel: u32) -> &[AtomicU32] {
        if channel >= self.layout.channels {
            return &[];
        }
        let frames = self.layout.max_frames as usize;
        let offset = base + channel as usize * frames * 4;
        debug_assert!(offset + frames * 4 <= self.len);
        // SAFETY: `Layout::new` legt die Puffer hinter den Kopf in die Abbildung, ausgerichtet
        // auf 64 Bytes, und `offset + frames * 4 <= total_size <= len` (beim Öffnen gegen die
        // Dateigröße geprüft). `AtomicU32` erlaubt jedes Bitmuster und gleichzeitige Zugriffe,
        // die Abbildung lebt so lange wie `self`.
        unsafe {
            std::slice::from_raw_parts(self.ptr.as_ptr().add(offset).cast::<AtomicU32>(), frames)
        }
    }
}

impl Drop for SharedBlock {
    fn drop(&mut self) {
        // SAFETY: `ptr` und `len` stammen aus dem `mmap` in `map`, die Abbildung wurde nie anders
        // freigegeben, und alle Referenzen in sie sind an `&self` gebunden und damit vorbei.
        let _ = unsafe { rustix::mm::munmap(self.ptr.as_ptr().cast(), self.len) };
    }
}

/// Monotone Uhr in ns, für beide Prozesse vergleichbar. Ohne Systemaufruf über den vDSO.
pub fn now_ns() -> u64 {
    let t = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    (t.tv_sec as u64)
        .wrapping_mul(1_000_000_000)
        .wrapping_add(t.tv_nsec as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_created_block_opens_with_the_same_layout() {
        let (block, fd) = SharedBlock::create(2, 128).unwrap();
        let other = SharedBlock::open(&fd).unwrap();
        assert_eq!(other.layout(), block.layout());
        assert_eq!(other.input(1).len(), 128);
        assert!(other.input(2).is_empty());
        block.input(1)[5].store(7, Ordering::Relaxed);
        assert_eq!(other.input(1)[5].load(Ordering::Relaxed), 7);
        assert!(block.layout().output_offset >= block.layout().input_offset + 2 * 128 * 4);
    }

    #[test]
    fn the_size_of_a_block_is_sealed() {
        let (_block, fd) = SharedBlock::create(2, 64).unwrap();
        assert!(rustix::fs::ftruncate(&fd, 16).is_err());
        assert!(rustix::fs::ftruncate(&fd, 1 << 20).is_err());
    }

    #[test]
    fn a_header_with_wrong_sizes_is_rejected() {
        let tamper: [fn(&Header); 5] = [
            |h| h.magic.store(1, Ordering::Relaxed),
            |h| h.version.store(99, Ordering::Relaxed),
            |h| h.max_frames.store(MAX_FRAMES + 1, Ordering::Relaxed),
            |h| h.output_offset.store(64, Ordering::Relaxed),
            |h| h.total_size.store(u32::MAX, Ordering::Relaxed),
        ];
        for f in tamper {
            let (block, fd) = SharedBlock::create(2, 64).unwrap();
            f(block.header());
            assert!(SharedBlock::open(&fd).is_err());
        }
    }

    #[test]
    fn layouts_outside_the_limits_do_not_exist() {
        assert!(Layout::new(0, 128).is_none());
        assert!(Layout::new(3, 128).is_none());
        assert!(Layout::new(2, 0).is_none());
        assert!(Layout::new(2, MAX_FRAMES + 1).is_none());
        assert!(Layout::new(2, MAX_FRAMES).is_some());
    }
}
