//! Streaming von langen Dateien: Hintergrund Threads dekodieren voraus in einen Ringpuffer.
//!
//! Die Lese Threads gehören einem festen Pool (siehe `streampool`), den sich alle Ströme teilen.
//! Ein `DiskStream` ist die Steuerseite eines Auftrags im Pool: der Pool dekodiert Blöcke und
//! schiebt sie als verschränktes Stereo (`f32`, wie `load_audio` bitgleich) in einen `rtrb` Ring.
//! Der Audio Thread hält nur den `StreamReader`, der aus dem Ring liest und sonst nichts tut.
//! Das Verwerfen eines `DiskStream` wartet auf keinen Thread, der Pool räumt den Auftrag ab.
//!
//! Aufgeschoben ([`DiskStream::open_deferred`]): Der Strom öffnet die Datei nicht und liest
//! nichts, bis die erste Suche kommt (die Steuerseite oder der Leser). Ein Strom, den nie jemand
//! sucht, kostet nur den Ring (der Speicher wird erst beim Füllen belegt) und einen leeren Eintrag
//! im Pool.
//!
//! Suchen: die Steuerseite setzt Ziel und erhöht die Generation. Der Lese Thread springt, merkt
//! sich, wie viele Samples er bis dahin geschoben hat (alles davor ist veraltet), und
//! veröffentlicht Generation, Ziel und diese Marke in einem Seqlock. Der Leser verwirft die
//! veralteten Samples und liefert bis dahin nichts.
//!
//! Formate: WAV über `hound`, FLAC, MP3 und OGG über `symphonia` (siehe `symstream`, Suchen mit
//! Dekodieren und Verwerfen bis zum Zielframe). Resampling: `open_resampled` wandelt im Lese
//! Thread auf eine Zielrate (siehe `streamresample`), Positionen und Länge zählen dann in Frames
//! der Zielrate.

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering, fence};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::LoadError;
use crate::streampool::{Job, Pool, Step};
use crate::streamresample::{Resampled, resampled_frames};
use crate::symstream::SymReader;

/// Frames je Dekodierschritt.
const BLOCK: usize = 2048;

#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    paused: AtomicBool,
    /// Gewünschte Position und Generation (Steuerseite schreibt).
    want_pos: AtomicU64,
    want_gen: AtomicU64,
    /// Seqlock: ungerade, solange der Lese Thread die Felder darunter schreibt.
    seq: AtomicU64,
    ack_gen: AtomicU64,
    ack_pos: AtomicU64,
    /// Samples, die beim Quittieren schon im Ring lagen und veraltet sind.
    stale_end: AtomicU64,
    eof: AtomicBool,
    underruns: AtomicU64,
}

/// Steuerseite eines Datenstroms. Beim Verwerfen räumt der Pool den Auftrag ab, ohne dass
/// jemand wartet.
pub struct DiskStream {
    shared: Arc<Shared>,
    pool: &'static Pool,
    rate: u32,
    frames: u64,
}

/// Audio Thread Seite: holt nur fertige Frames aus dem Ring, ohne Allokation oder Sperre.
pub struct StreamReader {
    shared: Arc<Shared>,
    ring: Consumer<f32>,
    generation: u64,
    popped: u64,
    pos: u64,
}

type Wav = hound::WavReader<BufReader<File>>;

/// Eine geöffnete Datei: WAV (`hound`) oder ein anderes Format (`symphonia`).
pub(crate) enum Source {
    Wav(Wav),
    Sym(Box<SymReader>),
    /// Eine der beiden, gewandelt auf eine andere Rate (immer Stereo).
    Resampled(Box<Resampled>),
}

fn is_wav(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
}

impl Source {
    /// Öffnet die Datei und wandelt sie auf `target`, wenn ihre Rate davon abweicht.
    fn open_at(path: &Path, target: Option<u32>) -> Result<Self, LoadError> {
        let source = Self::open(path)?;
        match target {
            None => Ok(source),
            Some(0) => Err(LoadError::InvalidRate),
            Some(rate) if rate == source.rate() => Ok(source),
            Some(rate) => Resampled::new(source, rate).map(|r| Self::Resampled(Box::new(r))),
        }
    }

    fn open(path: &Path) -> Result<Self, LoadError> {
        if is_wav(path) {
            let wav = hound::WavReader::open(path).map_err(|e| match e {
                hound::Error::IoError(e) => LoadError::Io(e),
                hound::Error::FormatError(_) => LoadError::Unsupported,
                other => LoadError::Decode(other.to_string()),
            })?;
            let spec = wav.spec();
            if spec.sample_rate == 0 || spec.channels == 0 {
                return Err(LoadError::InvalidRate);
            }
            Ok(Self::Wav(wav))
        } else {
            SymReader::open(path).map(|r| Self::Sym(Box::new(r)))
        }
    }

    pub(crate) fn rate(&self) -> u32 {
        match self {
            Self::Wav(w) => w.spec().sample_rate,
            Self::Sym(s) => s.rate(),
            Self::Resampled(r) => r.rate(),
        }
    }

    pub(crate) fn channels(&self) -> usize {
        match self {
            Self::Wav(w) => w.spec().channels as usize,
            Self::Sym(s) => s.channels(),
            Self::Resampled(_) => 2,
        }
    }

    /// Länge in Frames.
    pub(crate) fn frames(&self) -> u64 {
        match self {
            Self::Wav(w) => u64::from(w.duration()),
            Self::Sym(s) => s.frames(),
            Self::Resampled(r) => r.frames(),
        }
    }

    pub(crate) fn seek(&mut self, frame: u64) -> Result<(), LoadError> {
        match self {
            Self::Wav(w) => w
                .seek(frame as u32)
                .map_err(|e| LoadError::Decode(e.to_string())),
            Self::Sym(s) => s.seek(frame),
            Self::Resampled(r) => r.seek(frame),
        }
    }

    /// Liest höchstens `frames` Frames ab der Leseposition als `f32` nach `raw` (vorher geleert,
    /// verschränkt in der Kanalzahl der Datei). Weniger Frames heißen Dateiende oder Fehler.
    pub(crate) fn read(&mut self, frames: usize, raw: &mut Vec<f32>) -> Result<(), LoadError> {
        raw.clear();
        match self {
            Self::Wav(w) => {
                let want = frames * w.spec().channels as usize;
                decode_into(w, want, raw).map_err(|e| LoadError::Decode(e.to_string()))
            }
            Self::Sym(s) => {
                s.read(frames, raw);
                Ok(())
            }
            Self::Resampled(r) => r.read(frames, raw).map(|_| ()),
        }
    }
}

impl DiskStream {
    /// Öffnet eine Datei und startet den Lese Thread. `prefetch_secs` bestimmt die Größe des
    /// Rings. Die Datei wird in ihrer eigenen Rate geliefert (`sample_rate`).
    pub fn open(
        path: impl AsRef<Path>,
        prefetch_secs: f32,
    ) -> Result<(Self, StreamReader), LoadError> {
        Self::open_with(path.as_ref(), prefetch_secs, None)
    }

    /// Wie [`open`](Self::open), wandelt aber im Lese Thread auf `target_rate`, wenn die Datei
    /// eine andere Rate hat. Länge, Positionen und `seek` zählen dann in Frames der Zielrate
    /// (`frames` gleich [`resampled_frames`] der Dateilänge, wie `load_audio` sie liefert).
    pub fn open_resampled(
        path: impl AsRef<Path>,
        prefetch_secs: f32,
        target_rate: u32,
    ) -> Result<(Self, StreamReader), LoadError> {
        Self::open_with(path.as_ref(), prefetch_secs, Some(target_rate))
    }

    /// Wie [`open_resampled`](Self::open_resampled), öffnet die Datei aber erst bei der ersten
    /// Suche, im Pool (Issue #299). `frames` ist die Länge in Frames der Zielrate, die der Aufrufer
    /// schon kennt (etwa aus [`probe_resampled`](Self::probe_resampled)). Bis zur ersten Suche
    /// meldet der Leser [`poll`](StreamReader::poll) `false`, der Pool liest nichts und der Ring
    /// belegt keinen Speicher. Lässt sich die Datei dann nicht öffnen, endet der Strom wie hinter
    /// dem Dateiende (Stille, kein Fehler).
    pub fn open_deferred(
        path: impl AsRef<Path>,
        prefetch_secs: f32,
        target_rate: u32,
        frames: u64,
    ) -> Result<(Self, StreamReader), LoadError> {
        if target_rate == 0 {
            return Err(LoadError::InvalidRate);
        }
        let lazy = Lazy {
            path: path.as_ref().to_path_buf(),
            target: target_rate,
        };
        Self::start(Opened::Deferred(lazy), target_rate, frames, prefetch_secs)
    }

    fn open_with(
        path: &Path,
        prefetch_secs: f32,
        target: Option<u32>,
    ) -> Result<(Self, StreamReader), LoadError> {
        let source = Source::open_at(path, target)?;
        let (frames, rate) = (source.frames(), source.rate());
        Self::start(Opened::Now(source), rate, frames, prefetch_secs)
    }

    /// Legt Ring und Auftrag an und gibt den Auftrag in den Pool.
    fn start(
        opened: Opened,
        rate: u32,
        frames: u64,
        prefetch_secs: f32,
    ) -> Result<(Self, StreamReader), LoadError> {
        let pool = Pool::global()
            .ok_or_else(|| LoadError::Io(std::io::Error::other("kein Lese Thread gestartet")))?;
        let ring_frames = ((prefetch_secs.max(0.0) * rate as f32) as usize).max(2 * BLOCK);
        let (producer, consumer) = RingBuffer::new(ring_frames * 2);
        let shared = Arc::new(Shared::default());
        let deferred = matches!(opened, Opened::Deferred(_));
        // Ein aufgeschobener Strom hat schon eine Suche offen (Generation 1, nie quittiert): der
        // Leser ist nicht bereit, und der Pool tut nichts, bis die erste echte Suche kommt.
        let start_gen = u64::from(deferred);
        shared.want_gen.store(start_gen, Ordering::Relaxed);
        let (source, lazy) = match opened {
            Opened::Now(source) => (Some(source), None),
            Opened::Deferred(lazy) => (None, Some(lazy)),
        };
        let worker = Worker {
            shared: Arc::clone(&shared),
            source,
            lazy,
            total: frames,
            ring: producer,
            pos: 0,
            pushed: 0,
            gen_seen: start_gen,
            at_end: false,
            active: !deferred,
            raw: Vec::new(),
        };
        pool.add(Box::new(worker));
        let reader = StreamReader {
            shared: Arc::clone(&shared),
            ring: consumer,
            generation: 0,
            popped: 0,
            pos: 0,
        };
        let stream = Self {
            shared,
            pool,
            rate,
            frames,
        };
        Ok((stream, reader))
    }

    /// Liest nur den Kopf einer Datei: Rate und Länge in Frames. `None`, wenn sie sich nicht
    /// öffnen lässt oder ihre Länge nicht aus dem Kopf kennt (dann streamt nichts, die Datei
    /// wird ganz geladen).
    pub fn probe(path: impl AsRef<Path>) -> Option<(u32, u64)> {
        let source = Source::open(path.as_ref()).ok()?;
        Some((source.rate(), source.frames()))
    }

    /// Wie [`probe`](Self::probe), aber mit der Länge in Frames der Zielrate (die Rate ist die
    /// der Datei). `None` auch bei Zielrate 0.
    pub fn probe_resampled(path: impl AsRef<Path>, target_rate: u32) -> Option<(u32, u64)> {
        let (rate, frames) = Self::probe(path)?;
        if target_rate == 0 {
            return None;
        }
        let frames = resampled_frames(frames, rate, target_rate).ok()?;
        Some((rate, frames))
    }

    /// Springt zu `frame`. Daten davor werden verworfen, bis der Lese Thread am Ziel ist.
    pub fn seek(&self, frame: u64) {
        self.shared.want_pos.store(frame, Ordering::Relaxed);
        self.shared.want_gen.fetch_add(1, Ordering::Release);
        self.wake();
    }

    /// Hält den Lese Thread an oder lässt ihn weiterlaufen (für Tests und Leerlauf).
    pub fn set_paused(&self, paused: bool) {
        self.shared.paused.store(paused, Ordering::Release);
        self.wake();
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Länge der Datei in Frames.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Unterläufe seit dem Öffnen.
    pub fn underruns(&self) -> u64 {
        self.shared.underruns.load(Ordering::Relaxed)
    }

    fn wake(&self) {
        self.pool.wake();
    }
}

impl Drop for DiskStream {
    /// Meldet den Auftrag als beendet und kehrt sofort zurück. Der Pool schließt die Datei und
    /// gibt den Ring beim nächsten Durchgang frei (spätestens nach `TICK_MAX`), ohne dass der
    /// Aufrufer wartet. Kein Wecken: bei hunderten Strömen wären das hunderte Syscalls.
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

impl StreamReader {
    /// Übernimmt eine quittierte Suche (verwirft veraltete Samples). Liefert `true`, wenn der
    /// Leser auf der gewünschten Position steht und `read` Daten liefern kann, `false` solange
    /// eine Suche aussteht. Nur Atomics und Ring, zählt keinen Unterlauf.
    pub fn poll(&mut self) -> bool {
        let sh = &*self.shared;
        let s1 = sh.seq.load(Ordering::Acquire);
        let acked = sh.ack_gen.load(Ordering::Relaxed);
        let ack_pos = sh.ack_pos.load(Ordering::Relaxed);
        let stale_end = sh.stale_end.load(Ordering::Relaxed);
        fence(Ordering::Acquire);
        if s1 & 1 == 1 || sh.seq.load(Ordering::Relaxed) != s1 {
            return false;
        }
        if acked != self.generation {
            let skip = stale_end.saturating_sub(self.popped) as usize;
            if skip > 0 {
                let n = skip.min(self.ring.slots()) / 2 * 2;
                if n > 0
                    && let Ok(chunk) = self.ring.read_chunk(n)
                {
                    chunk.commit_all();
                    self.popped += n as u64;
                }
                if (stale_end.saturating_sub(self.popped)) > 0 {
                    return false;
                }
            }
            self.generation = acked;
            self.pos = ack_pos;
        }
        sh.want_gen.load(Ordering::Acquire) == self.generation
    }

    /// Fordert eine Suche an, ohne den Lese Thread zu wecken (kein Syscall, für den Audio
    /// Thread). Der Pool schaut spätestens nach `TICK_MAX` (20 ms) nach. Bis [`poll`] wieder
    /// `true` meldet, liefert `read` nichts.
    ///
    /// [`poll`]: StreamReader::poll
    pub fn seek(&mut self, frame: u64) {
        self.shared.want_pos.store(frame, Ordering::Relaxed);
        self.shared.want_gen.fetch_add(1, Ordering::Release);
    }

    /// Füllt `out` mit verschränkten Stereo Samples und liefert die Zahl der Frames. Weniger als
    /// gefragt heißt Unterlauf (gezählt) oder Dateiende (nicht gezählt). Nur Atomics und Ring.
    pub fn read(&mut self, out: &mut [f32]) -> usize {
        if !self.poll() {
            return self.underrun();
        }
        let sh = &*self.shared;
        let eof = sh.eof.load(Ordering::Acquire);
        let want = out.len() / 2 * 2;
        // Nur ganze Frames, damit links und rechts nie verrutschen.
        let mut n = want.min(self.ring.slots()) / 2 * 2;
        if n > 0 {
            if let Ok(chunk) = self.ring.read_chunk(n) {
                let (a, b) = chunk.as_slices();
                out[..a.len()].copy_from_slice(a);
                out[a.len()..a.len() + b.len()].copy_from_slice(b);
                chunk.commit_all();
                self.popped += n as u64;
                self.pos += (n / 2) as u64;
            } else {
                n = 0;
            }
        }
        if n < want && !eof {
            sh.underruns.fetch_add(1, Ordering::Relaxed);
        }
        n / 2
    }

    fn underrun(&self) -> usize {
        self.shared.underruns.fetch_add(1, Ordering::Relaxed);
        0
    }

    /// Unterläufe seit dem Öffnen.
    pub fn underruns(&self) -> u64 {
        self.shared.underruns.load(Ordering::Relaxed)
    }

    /// Position des nächsten Frames in der Datei.
    pub fn position(&self) -> u64 {
        self.pos
    }
}

/// Wie ein aufgeschobener Strom seine Datei öffnet.
struct Lazy {
    path: PathBuf,
    target: u32,
}

enum Opened {
    Now(Source),
    Deferred(Lazy),
}

/// Der Auftrag im Pool: die Leseseite des Rings samt Datei.
struct Worker {
    shared: Arc<Shared>,
    /// `None`, solange ein aufgeschobener Strom nicht gesucht wurde (oder die Datei sich nicht
    /// öffnen ließ).
    source: Option<Source>,
    lazy: Option<Lazy>,
    /// Länge in Frames, bis die Datei offen ist: der Wert des Aufrufers, danach der der Datei.
    total: u64,
    ring: Producer<f32>,
    pos: u64,
    /// Samples, die in den Ring geschoben wurden.
    pushed: u64,
    gen_seen: u64,
    at_end: bool,
    /// Ein aufgeschobener Strom liest erst nach der ersten Suche.
    active: bool,
    raw: Vec<f32>,
}

impl Job for Worker {
    fn step(&mut self) -> Step {
        let sh = Arc::clone(&self.shared);
        if sh.stop.load(Ordering::Acquire) {
            return Step::Done;
        }
        if sh.paused.load(Ordering::Acquire) {
            return Step::Idle;
        }
        let want = sh.want_gen.load(Ordering::Acquire);
        if want != self.gen_seen {
            self.seek(want, sh.want_pos.load(Ordering::Relaxed));
            return Step::Worked;
        }
        if !self.active || self.at_end || self.ring.slots() < BLOCK * 2 {
            return Step::Idle;
        }
        self.fill_block();
        Step::Worked
    }
}

impl Worker {
    fn seek(&mut self, generation: u64, target: u64) {
        self.active = true;
        if self.source.is_none()
            && let Some(lazy) = self.lazy.take()
        {
            // Misslingt das Öffnen, bleibt `source` leer: der Strom endet wie hinter dem Ende.
            self.source = Source::open_at(&lazy.path, Some(lazy.target)).ok();
            self.total = self.source.as_ref().map_or(0, Source::frames);
        }
        let total = self.total;
        self.pos = target.min(total);
        // Fehler lassen die Position stehen; der nächste Block meldet dann das Ende.
        self.at_end = match self.source.as_mut() {
            Some(source) => source.seek(self.pos).is_err() || self.pos >= total,
            None => true,
        };
        self.gen_seen = generation;
        let sh = &self.shared;
        let s = sh.seq.load(Ordering::Relaxed);
        sh.seq.store(s + 1, Ordering::Relaxed);
        fence(Ordering::Release);
        sh.ack_gen.store(generation, Ordering::Relaxed);
        sh.ack_pos.store(self.pos, Ordering::Relaxed);
        sh.stale_end.store(self.pushed, Ordering::Relaxed);
        sh.eof.store(self.at_end, Ordering::Relaxed);
        sh.seq.store(s + 2, Ordering::Release);
    }

    fn fill_block(&mut self) {
        let Some(source) = self.source.as_mut() else {
            self.at_end = true;
            self.shared.eof.store(true, Ordering::Release);
            return;
        };
        let total = source.frames();
        let ch = source.channels();
        let want = BLOCK.min((total - self.pos) as usize);
        let ok = source.read(want, &mut self.raw);
        let frames = self.raw.len() / ch;
        let (l, r) = crate::to_stereo(&self.raw[..frames * ch], ch);
        let stereo: Vec<f32> = l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]).collect();
        // Platz wurde vor dem Aufruf geprüft, nur dieser Thread schreibt.
        if self.ring.push_entire_slice(&stereo).is_ok() {
            self.pushed += stereo.len() as u64;
            self.pos += frames as u64;
        }
        if ok.is_err() || frames < want || self.pos >= total {
            self.at_end = true;
            self.shared.eof.store(true, Ordering::Release);
        }
    }
}

/// Dekodiert höchstens `want` Samples ab der Leseposition von `wav` als `f32` nach `raw`
/// (vorher geleert). Dieselbe Umrechnung für den Strom und für [`read_span`].
fn decode_into(wav: &mut Wav, want: usize, raw: &mut Vec<f32>) -> Result<(), hound::Error> {
    let spec = wav.spec();
    raw.clear();
    match spec.sample_format {
        hound::SampleFormat::Float => wav
            .samples::<f32>()
            .take(want)
            .try_for_each(|s| s.map(|v| raw.push(v))),
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            wav.samples::<i32>()
                .take(want)
                .try_for_each(|s| s.map(|v| raw.push(v as f32 / max)))
        }
    }
}

/// Liest `frames` Frames ab Frame `start` einer Datei (WAV, FLAC, MP3, OGG) als getrennte Kanäle
/// (bitgleich zu dem, was der Strom an dieser Stelle liefert). Kürzer, wenn die Datei früher
/// endet, leer hinter ihrem Ende. Für den Schleifen Kopf im Speicher (ADR 0031), nur auf der
/// Steuerseite.
pub fn read_span(
    path: impl AsRef<Path>,
    start: u64,
    frames: usize,
) -> Result<(Vec<f32>, Vec<f32>), LoadError> {
    span(path.as_ref(), None, start, frames)
}

/// Wie [`read_span`], aber auf `target_rate` gewandelt: `start` und `frames` zählen in Frames der
/// Zielrate, das Ergebnis ist das, was der Strom aus [`DiskStream::open_resampled`] an dieser
/// Stelle liefert.
pub fn read_span_resampled(
    path: impl AsRef<Path>,
    target_rate: u32,
    start: u64,
    frames: usize,
) -> Result<(Vec<f32>, Vec<f32>), LoadError> {
    span(path.as_ref(), Some(target_rate), start, frames)
}

fn span(
    path: &Path,
    target: Option<u32>,
    start: u64,
    frames: usize,
) -> Result<(Vec<f32>, Vec<f32>), LoadError> {
    let mut source = Source::open_at(path, target)?;
    let total = source.frames();
    if start >= total {
        return Ok((Vec::new(), Vec::new()));
    }
    let ch = source.channels();
    let want = usize::try_from(total - start).map_or(frames, |left| left.min(frames));
    source.seek(start)?;
    let mut raw = Vec::with_capacity(want * ch);
    source.read(want, &mut raw)?;
    Ok(crate::to_stereo(&raw[..raw.len() / ch * ch], ch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{Duration, Instant};

    const RATE: u32 = 44_100;

    fn temp_wav(frames: usize, channels: u16) -> std::path::PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let path = std::env::temp_dir().join(format!(
            "arpeo-diskstream-{}-{}.wav",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let spec = hound::WavSpec {
            channels,
            sample_rate: RATE,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..frames {
            for c in 0..channels {
                w.write_sample(((i * 7 + c as usize * 3) % 2000) as f32 / 1000.0 - 1.0)
                    .unwrap();
            }
        }
        w.finalize().unwrap();
        path
    }

    fn reference(path: &Path) -> Vec<f32> {
        let b = crate::load_audio(path, RATE).unwrap();
        b.left
            .iter()
            .zip(&b.right)
            .flat_map(|(l, r)| [*l, *r])
            .collect()
    }

    /// Liest bis `frames` Frames da sind oder die Zeit abläuft.
    fn read_frames(r: &mut StreamReader, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        let mut got = 0;
        let end = Instant::now() + Duration::from_secs(10);
        while got < frames && Instant::now() < end {
            let n = r.read(&mut out[got * 2..]);
            got += n;
            if n == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        out.truncate(got * 2);
        out
    }

    #[test]
    fn stream_matches_full_decode() {
        let path = temp_wav(30_000, 2);
        let expect = reference(&path);
        let (_s, mut r) = DiskStream::open(&path, 0.1).unwrap();
        let got = read_frames(&mut r, 30_000);
        assert_eq!(got, expect);
        assert_eq!(r.read(&mut [0.0; 8]), 0);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn mono_is_doubled_like_full_decode() {
        let path = temp_wav(5_000, 1);
        let expect = reference(&path);
        let (_s, mut r) = DiskStream::open(&path, 0.05).unwrap();
        assert_eq!(read_frames(&mut r, 5_000), expect);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn seek_reads_from_new_position() {
        let path = temp_wav(30_000, 2);
        let expect = reference(&path);
        let (s, mut r) = DiskStream::open(&path, 0.1).unwrap();
        assert_eq!(read_frames(&mut r, 100), expect[..200]);
        s.seek(20_000);
        // Gesucht wird, bis die neue Position geliefert wird; alte Daten dürfen nie auftauchen.
        let got = read_frames(&mut r, 500);
        assert_eq!(got, expect[40_000..41_000]);
        assert_eq!(r.position(), 20_500);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn reader_seek_without_wake_reaches_new_position() {
        let path = temp_wav(30_000, 2);
        let expect = reference(&path);
        let (_s, mut r) = DiskStream::open(&path, 0.1).unwrap();
        assert_eq!(read_frames(&mut r, 100), expect[..200]);
        r.seek(12_000);
        assert!(!r.poll(), "seek pending until acknowledged");
        assert_eq!(r.read(&mut [0.0; 8]), 0);
        let end = Instant::now() + Duration::from_secs(10);
        while !r.poll() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(r.poll());
        assert_eq!(r.position(), 12_000);
        assert_eq!(read_frames(&mut r, 300), expect[24_000..24_600]);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn seek_past_end_ends_stream() {
        let path = temp_wav(1_000, 2);
        let (s, mut r) = DiskStream::open(&path, 0.1).unwrap();
        s.seek(5_000);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(r.read(&mut [0.0; 64]), 0);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn underrun_is_counted_when_worker_paused() {
        let path = temp_wav(30_000, 2);
        let (s, mut r) = DiskStream::open(&path, 0.1).unwrap();
        s.set_paused(true);
        s.seek(10_000);
        std::thread::sleep(Duration::from_millis(100));
        let before = r.underruns();
        assert_eq!(r.read(&mut [0.0; 64]), 0);
        assert!(r.underruns() > before);
        assert_eq!(s.underruns(), r.underruns());
        s.set_paused(false);
        assert_eq!(read_frames(&mut r, 10).len(), 20);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn drop_does_not_wait_for_the_pool() {
        let path = temp_wav(30_000, 2);
        let (s, r) = DiskStream::open(&path, 0.1).unwrap();
        let t = Instant::now();
        drop(s);
        assert!(t.elapsed() < Duration::from_millis(50));
        drop(r);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn deferred_stream_is_idle_until_the_first_seek() {
        let path = temp_wav(30_000, 2);
        let expect = reference(&path);
        let (s, mut r) = DiskStream::open_deferred(&path, 0.1, RATE, 30_000).unwrap();
        // Die Datei wird erst bei der Suche geöffnet: ohne sie geht es auch ohne Datei.
        std::thread::sleep(Duration::from_millis(60));
        assert!(!r.poll(), "ohne Suche nicht bereit");
        assert_eq!(r.read(&mut [0.0; 8]), 0);
        assert_eq!(r.ring.slots(), 0, "nichts gelesen");
        s.seek(12_000);
        assert_eq!(read_frames(&mut r, 400), expect[24_000..24_800]);
        assert_eq!(r.position(), 12_400);
        // Ein zweites Mal vom Anfang, auch vom Leser aus ohne Wecken.
        r.seek(0);
        let end = Instant::now() + Duration::from_secs(10);
        while !r.poll() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(read_frames(&mut r, 30_000), expect);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn deferred_stream_reader_can_start_it_without_waking() {
        let path = temp_wav(30_000, 2);
        let expect = reference(&path);
        let (_s, mut r) = DiskStream::open_deferred(&path, 0.1, RATE, 30_000).unwrap();
        r.seek(5_000);
        let end = Instant::now() + Duration::from_secs(10);
        while !r.poll() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(read_frames(&mut r, 300), expect[10_000..10_600]);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn deferred_stream_of_a_missing_file_ends_like_end_of_file() {
        let (s, mut r) =
            DiskStream::open_deferred("/nonexistent/long.wav", 0.1, RATE, 30_000).unwrap();
        s.seek(0);
        std::thread::sleep(Duration::from_millis(80));
        assert!(r.poll());
        assert_eq!(r.read(&mut [0.0; 64]), 0);
        assert!(DiskStream::open_deferred("x.wav", 0.1, 0, 10).is_err());
    }

    #[test]
    fn deferred_stream_matches_the_resampled_stream() {
        let path = temp_wav(30_000, 2);
        let (_s, mut eager) = DiskStream::open_resampled(&path, 0.1, 48_000).unwrap();
        let frames = DiskStream::probe_resampled(&path, 48_000).unwrap().1;
        let (s, mut lazy) = DiskStream::open_deferred(&path, 0.1, 48_000, frames).unwrap();
        s.seek(0);
        let n = frames as usize;
        assert_eq!(read_frames(&mut lazy, n), read_frames(&mut eager, n));
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn read_span_matches_the_stream_and_clips_at_the_end() {
        let path = temp_wav(30_000, 2);
        let expect = reference(&path);
        let (l, r) = read_span(&path, 1_000, 500).unwrap();
        let both: Vec<f32> = l.iter().zip(&r).flat_map(|(l, r)| [*l, *r]).collect();
        assert_eq!(both, expect[2_000..3_000]);
        assert_eq!(read_span(&path, 29_900, 500).unwrap().0.len(), 100);
        assert!(read_span(&path, 40_000, 500).unwrap().0.is_empty());
        let mono = temp_wav(5_000, 1);
        let (l, r) = read_span(&mono, 10, 20).unwrap();
        assert_eq!((l.len(), l == r), (20, true));
        std::fs::remove_file(path).ok();
        std::fs::remove_file(mono).ok();
    }

    #[test]
    fn rejects_non_wav() {
        assert!(DiskStream::open("/nonexistent/file.wav", 1.0).is_err());
    }
}
