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
//! Noten und Regler der Tastatur kommen über einen Ring aus gepackten Wörtern ([`PackedEvent`]) mit fortlaufender
//! Schreibnummer `note_write` (nur Client) und Lesenummer `note_read` (nur Host). Er ist nicht an
//! einen Block gebunden: fällt ein Block aus, kommen seine Noten mit dem nächsten, ein Loslassen
//! geht also nie verloren. Läuft er voll, erhöht der Client `note_panic` und der Host lässt alles
//! los und überspringt die Noten vor `note_panic_at`.
//!
//! Automation der Parameter kommt über einen zweiten Ring gleicher Bauart ([`pack_param`],
//! `param_write`, `param_read`), die Werte normalisiert von 0 bis 1. Ist er voll, nimmt der Client
//! nichts an und versucht es mit dem nächsten Block wieder. Position, Tempo und Laufen des Transports stehen als einzelne Wörter im Kopf.
//!
//! Neben dem Haupt Eingang gibt es einen Eingang für den Sidechain, den der Client mit `side`
//! ankündigt, und neben dem Haupt Ausgang [`EXTRA_OUTPUTS`] weitere, die der Host mit jedem Block
//! schreibt, soweit das Plugin sie hat.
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
pub const VERSION: u32 = 6;
/// Höchstens so viele Kanäle je Richtung. Stufe 2 kennt nur Stereo.
pub const MAX_CHANNELS: u32 = 2;
/// So viele Ausgänge eines Plugins neben dem Haupt Ausgang werden bedient.
pub const EXTRA_OUTPUTS: u32 = 15;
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

/// Plätze im Noten Ring, eine Zweierpotenz.
pub const NOTE_RING: usize = 1024;

/// Plätze im Ring der Automation, eine Zweierpotenz.
pub const PARAM_RING: usize = 1024;

/// Ein Wert der Automation als Wort für den Ring: Kennung des Parameters (obere 32 Bit) und der
/// normalisierte Wert (Bits eines `f32`).
pub fn pack_param(id: u32, value: f32) -> u64 {
    u64::from(id) << 32 | u64::from(value.to_bits())
}

/// Kennung und Wert aus einem Wort des Rings, der Wert auf 0 bis 1 begrenzt (nicht endlich ist 0).
pub fn unpack_param(word: u64) -> (u32, f32) {
    let value = f32::from_bits(word as u32);
    let value = if value.is_finite() { value } else { 0.0 };
    ((word >> 32) as u32, value.clamp(0.0, 1.0))
}

/// Eine Note im Ring: Frame im Block (untere 32 Bit), Anschlag (16 Bit), Tonhöhe (8 Bit) und ob
/// sie beginnt (oberstes Byte).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PackedNote {
    /// Frame im Block, zu dem die Note gehört.
    pub offset: u32,
    /// MIDI Tonhöhe, 0 bis 127.
    pub key: u8,
    /// Anschlag 0 bis 1, beim Loslassen ohne Bedeutung.
    pub velocity: f32,
    /// Ob die Note beginnt, sonst endet sie.
    pub on: bool,
}

impl PackedNote {
    /// Als Wort für den Ring.
    pub fn pack(self) -> u64 {
        let velocity = (self.velocity.clamp(0.0, 1.0) * 65_535.0).round() as u64;
        u64::from(self.offset)
            | velocity << 32
            | u64::from(self.key & 0x7f) << 48
            | u64::from(self.on) << 56
    }

    /// Aus einem Wort des Rings. Jedes Bitmuster ergibt eine gültige Note.
    pub fn unpack(word: u64) -> Self {
        Self {
            offset: word as u32,
            key: (word >> 48) as u8 & 0x7f,
            velocity: (word >> 32) as u16 as f32 / 65_535.0,
            on: (word >> 56) as u8 != 0,
        }
    }
}

/// Nummer in [`PackedControl::number`]: Druck auf die ganze Tastatur (Channel Pressure).
pub const CONTROL_PRESSURE: u8 = 128;
/// Nummer in [`PackedControl::number`]: das Pitch Rad.
pub const CONTROL_PITCH: u8 = 129;
/// Kennzeichen eines [`PackedControl`] im obersten Byte.
const CONTROL_KIND: u8 = 2;

/// Ein Regler der Tastatur im selben Ring wie die Noten: Frame im Block (untere 32 Bit), Wert (16
/// Bit), Nummer (8 Bit) und ein eigenes Kennzeichen im obersten Byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PackedControl {
    /// Frame im Block, ab dem er gilt.
    pub offset: u32,
    /// MIDI Controller 0 bis 127, [`CONTROL_PRESSURE`] oder [`CONTROL_PITCH`].
    pub number: u8,
    /// 0 bis 127, beim Pitch Rad 0 bis 16383 mit 8192 in der Mitte.
    pub value: u16,
}

impl PackedControl {
    /// Als Wort für den Ring.
    pub fn pack(self) -> u64 {
        u64::from(self.offset)
            | u64::from(self.value) << 32
            | u64::from(self.number) << 48
            | u64::from(CONTROL_KIND) << 56
    }

    /// Größter Wert dieses Reglers.
    fn max(self) -> u16 {
        if self.number == CONTROL_PITCH {
            0x3fff
        } else {
            0x7f
        }
    }

    /// Als MIDI Nachricht auf Kanal 1, samt ihrer Länge.
    pub fn midi(self) -> ([u8; 3], usize) {
        let (low, high) = ((self.value & 0x7f) as u8, (self.value >> 7) as u8 & 0x7f);
        match self.number {
            CONTROL_PITCH => ([0xe0, low, high], 3),
            CONTROL_PRESSURE => ([0xd0, low, 0], 2),
            number => ([0xb0, number, low], 3),
        }
    }

    /// Von 0 bis 1, die Mitte des Pitch Rads ist genau 0.5.
    pub fn normalized(self) -> f64 {
        let value = f64::from(self.value);
        if self.number == CONTROL_PITCH {
            value / 16_384.0
        } else {
            value / 127.0
        }
    }
}

/// Ein Wort aus dem Ring der Noten.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PackedEvent {
    /// Eine Note.
    Note(PackedNote),
    /// Ein Regler der Tastatur.
    Control(PackedControl),
}

impl PackedEvent {
    /// Aus einem Wort des Rings, `None` bei einem Regler, den es nicht gibt. Der Wert ist
    /// begrenzt.
    pub fn unpack(word: u64) -> Option<Self> {
        if (word >> 56) as u8 != CONTROL_KIND {
            return Some(Self::Note(PackedNote::unpack(word)));
        }
        let mut control = PackedControl {
            offset: word as u32,
            number: (word >> 48) as u8,
            value: (word >> 32) as u16,
        };
        control.value = control.value.min(control.max());
        (control.number <= CONTROL_PITCH).then_some(Self::Control(control))
    }

    /// Frame im Block.
    pub fn offset(self) -> u32 {
        match self {
            Self::Note(note) => note.offset,
            Self::Control(control) => control.offset,
        }
    }
}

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
    /// Abstand des Noten Rings vom Anfang in Bytes.
    pub notes_offset: AtomicU32,
    /// Abstand des Rings der Automation vom Anfang in Bytes.
    pub params_offset: AtomicU32,
    /// Abstand des ersten Eingangs Puffers vom Anfang in Bytes.
    pub input_offset: AtomicU32,
    /// Abstand des ersten Ausgangs Puffers vom Anfang in Bytes.
    pub output_offset: AtomicU32,
    /// Abstand des Sidechain Eingangs vom Anfang in Bytes.
    pub side_offset: AtomicU32,
    /// Abstand der weiteren Ausgänge vom Anfang in Bytes.
    pub extra_offset: AtomicU32,
    /// Gesamtgröße in Bytes.
    pub total_size: AtomicU32,
    /// Nummer des zuletzt angeforderten Blocks. Schreibt nur der Client, Futex für den Host.
    pub request: AtomicU32,
    /// Nummer des zuletzt fertigen Blocks. Schreibt nur der Host, Futex für den Client.
    pub done: AtomicU32,
    /// Frames im angeforderten Block.
    pub frames: AtomicU32,
    /// Ob der angeforderte Block einen Sidechain hat (nicht 0), sonst ist der Eingang still.
    pub side: AtomicU32,
    /// Ergebnis des zuletzt fertigen Blocks, `RESULT_*`.
    pub result: AtomicU32,
    /// So viele Noten hat der Client bisher in den Ring gelegt.
    pub note_write: AtomicU32,
    /// So viele Noten hat der Host bisher aus dem Ring genommen.
    pub note_read: AtomicU32,
    /// Ändert sich der Wert, lässt der Host alle Noten los.
    pub note_panic: AtomicU32,
    /// So viele Werte der Automation hat der Client bisher in den Ring gelegt.
    pub param_write: AtomicU32,
    /// So viele Werte der Automation hat der Host bisher aus dem Ring genommen.
    pub param_read: AtomicU32,
    /// Ob der Transport läuft (nicht 0).
    pub playing: AtomicU32,
    /// Kennung des Audio Threads im Host (`gettid`), 0 solange er nicht läuft.
    pub host_tid: AtomicU32,
    /// Stand von `note_write` beim letzten `note_panic`: Noten davor spielt der Host nicht mehr.
    pub note_panic_at: AtomicU32,
    /// Tempo in Schlägen je Minute, Bits eines `f64`.
    pub tempo: AtomicU64,
    /// Songposition in Schlägen am Anfang des Blocks, Bits eines `f64`.
    pub beats: AtomicU64,
    /// Songposition in Sekunden am Anfang des Blocks, Bits eines `f64`.
    pub seconds: AtomicU64,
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
    /// Abstand des Noten Rings in Bytes.
    pub notes_offset: usize,
    /// Abstand des Rings der Automation in Bytes.
    pub params_offset: usize,
    /// Abstand des ersten Eingangs Puffers in Bytes.
    pub input_offset: usize,
    /// Abstand des ersten Ausgangs Puffers in Bytes.
    pub output_offset: usize,
    /// Abstand des Sidechain Eingangs in Bytes.
    pub side_offset: usize,
    /// Abstand der weiteren Ausgänge in Bytes, lückenlos hintereinander.
    pub extra_offset: usize,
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
        let notes_offset = align_up(size_of::<Header>());
        let params_offset = notes_offset + align_up(NOTE_RING * size_of::<u64>());
        let input_offset = params_offset + align_up(PARAM_RING * size_of::<u64>());
        let output_offset = input_offset + buffers;
        let side_offset = output_offset + buffers;
        let extra_offset = side_offset + buffers;
        let extra = EXTRA_OUTPUTS as usize * channels as usize * max_frames as usize * 4;
        Some(Self {
            channels,
            max_frames,
            notes_offset,
            params_offset,
            input_offset,
            output_offset,
            side_offset,
            extra_offset,
            total_size: extra_offset + align_up(extra),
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
            && get(&header.notes_offset) as usize == layout.notes_offset
            && get(&header.params_offset) as usize == layout.params_offset
            && get(&header.input_offset) as usize == layout.input_offset
            && get(&header.output_offset) as usize == layout.output_offset
            && get(&header.side_offset) as usize == layout.side_offset
            && get(&header.extra_offset) as usize == layout.extra_offset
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
        set(&h.notes_offset, layout.notes_offset);
        set(&h.params_offset, layout.params_offset);
        set(&h.input_offset, layout.input_offset);
        set(&h.output_offset, layout.output_offset);
        set(&h.side_offset, layout.side_offset);
        set(&h.extra_offset, layout.extra_offset);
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
            notes_offset: 0,
            params_offset: 0,
            input_offset: 0,
            output_offset: 0,
            side_offset: 0,
            extra_offset: 0,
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

    /// Platz `index` im Noten Ring, `index` zählt fortlaufend und läuft um.
    pub fn note(&self, index: u32) -> &AtomicU64 {
        self.word(self.layout.notes_offset, index as usize % NOTE_RING)
    }

    /// Platz `index` im Ring der Automation, `index` zählt fortlaufend und läuft um.
    pub fn param(&self, index: u32) -> &AtomicU64 {
        self.word(self.layout.params_offset, index as usize % PARAM_RING)
    }

    /// Wort `slot` des Rings, der bei `base` beginnt. `slot` muss unter seiner Größe liegen.
    fn word(&self, base: usize, slot: usize) -> &AtomicU64 {
        let offset = base + slot * size_of::<u64>();
        debug_assert!(offset + size_of::<u64>() <= self.len);
        // SAFETY: `Layout::new` legt `NOTE_RING` und `PARAM_RING` Wörter hinter den Kopf, auf 64
        // Bytes ausgerichtet und innerhalb von `total_size <= len` (beim Öffnen gegen die
        // Dateigröße geprüft). `note` und `param`, die einzigen Aufrufer, geben den Anfang ihres
        // Rings und einen `slot` unter seiner Größe. `AtomicU64` erlaubt jedes Bitmuster und gleichzeitige
        // Zugriffe, die Abbildung lebt so lange wie `self`.
        unsafe { &*self.ptr.as_ptr().add(offset).cast::<AtomicU64>() }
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

    /// Puffer des Sidechain Eingangs von Kanal `channel`, wie [`SharedBlock::input`].
    pub fn side(&self, channel: u32) -> &[AtomicU32] {
        self.buffer(self.layout.side_offset, channel)
    }

    /// Puffer des weiteren Ausgangs `output` (ab 0) von Kanal `channel`. Leer, wenn es ihn nicht
    /// gibt.
    pub fn extra(&self, output: u32, channel: u32) -> &[AtomicU32] {
        if output >= EXTRA_OUTPUTS {
            return &[];
        }
        let size = self.layout.channels as usize * self.layout.max_frames as usize * 4;
        self.buffer(self.layout.extra_offset + output as usize * size, channel)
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
    fn controls_share_the_ring_with_the_notes() {
        let control = |number, value| PackedControl {
            offset: 7,
            number,
            value,
        };
        let unpack = |c: PackedControl| PackedEvent::unpack(c.pack());
        let pitch = control(CONTROL_PITCH, 8192);
        assert_eq!(unpack(pitch), Some(PackedEvent::Control(pitch)));
        assert_eq!(pitch.midi(), ([0xe0, 0, 0x40], 3));
        assert_eq!(pitch.normalized(), 0.5);
        assert_eq!(control(1, 127).normalized(), 1.0);
        assert_eq!(control(1, 5).midi(), ([0xb0, 1, 5], 3));
        assert_eq!(control(CONTROL_PRESSURE, 5).midi(), ([0xd0, 5, 0], 2));
        let clamped = Some(PackedEvent::Control(control(1, 127)));
        assert_eq!(unpack(control(1, u16::MAX)), clamped);
        assert_eq!(unpack(control(130, 1)), None);
        let note = PackedNote {
            offset: 3,
            key: 1,
            velocity: 1.0,
            on: true,
        };
        let unpacked = PackedEvent::unpack(note.pack());
        assert_eq!(unpacked, Some(PackedEvent::Note(note)));
    }

    #[test]
    fn notes_survive_the_ring() {
        let (block, fd) = SharedBlock::create(2, 64).unwrap();
        let other = SharedBlock::open(&fd).unwrap();
        let note = PackedNote {
            offset: 8191,
            key: 127,
            velocity: 1.0,
            on: true,
        };
        block
            .note(NOTE_RING as u32 + 3)
            .store(note.pack(), Ordering::Relaxed);
        assert_eq!(
            PackedNote::unpack(other.note(3).load(Ordering::Relaxed)),
            note
        );
        let off = PackedNote { on: false, ..note };
        assert_eq!(PackedNote::unpack(off.pack()), off);
        assert_eq!(PackedNote::unpack(u64::MAX).key, 127);
        // Der letzte Platz überschreibt nicht den Eingang.
        block
            .note(NOTE_RING as u32 - 1)
            .store(u64::MAX, Ordering::Relaxed);
        assert_eq!(block.input(0)[0].load(Ordering::Relaxed), 0);
    }

    #[test]
    fn automation_survives_the_ring_and_stays_between_notes_and_audio() {
        let (block, fd) = SharedBlock::create(2, 64).unwrap();
        let other = SharedBlock::open(&fd).unwrap();
        let word = pack_param(u32::MAX - 1, 0.625);
        block
            .param(PARAM_RING as u32 + 2)
            .store(word, Ordering::Relaxed);
        let got = unpack_param(other.param(2).load(Ordering::Relaxed));
        assert_eq!(got, (u32::MAX - 1, 0.625));
        assert_eq!(unpack_param(pack_param(1, f32::NAN)), (1, 0.0));
        assert_eq!(unpack_param(pack_param(1, 7.0)), (1, 1.0));
        block.param(0).store(u64::MAX, Ordering::Relaxed);
        block
            .param(PARAM_RING as u32 - 1)
            .store(u64::MAX, Ordering::Relaxed);
        let last = block.note(NOTE_RING as u32 - 1).load(Ordering::Relaxed);
        assert_eq!(last, 0);
        assert_eq!(block.input(0)[0].load(Ordering::Relaxed), 0);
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
