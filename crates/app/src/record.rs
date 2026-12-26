//! Aufnahme vom Eingang in eine WAV Datei.
//!
//! Der Eingabe Callback (Audio Thread) ruft nur [`InputSink::push`]: das schreibt in einen
//! vorab angelegten Ringpuffer und zählt, was nicht mehr hineinpasst. Ein eigener Thread
//! ([`start`]) leert den Ring und schreibt eine 32 Bit Float WAV. Ein Rückstau im Schreiber
//! kostet Samples (gezählt), nie den Callback.

use rustdaw_engine::Motion;
use std::ffi::OsStr;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::live_peaks::{self, FRAMES_PER_PEAK, Peak, PeakReducer, PeakRx, PeakTx, RING_PEAKS};

/// Format der Aufnahme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// Kanalzahl, interleaved.
    pub channels: u16,
    /// Sample Rate in Hz.
    pub sample_rate: u32,
}

/// Die Seite des Audio Threads: kein Allokieren, keine Sperre, keine Ausgabe, kein Panic.
pub struct InputSink {
    producer: Producer<f32>,
    dropped: Arc<AtomicU64>,
    /// Verlorene Samples, die als Stille nachgeholt werden, sobald im Ring wieder Platz ist.
    /// Ohne sie rückte alles nach einem Verlust früher und die Aufnahme passte nicht mehr zur
    /// Zeitleiste.
    owed: usize,
}

impl InputSink {
    /// Legt einen Block interleaved Samples in den Ring und liefert, wie viele hineinpassten.
    /// Der Rest geht verloren und wird gezählt. Der Verlust wird später als Stille eingefügt
    /// (zuerst, vor neuen Daten), damit die Dauer der Datei der der Aufnahme entspricht.
    pub fn push(&mut self, data: &[f32]) -> usize {
        if self.owed > 0 {
            let k = self.owed.min(self.producer.slots());
            if k > 0
                && let Ok(chunk) = self.producer.write_chunk_uninit(k)
            {
                chunk.fill_from_iter(std::iter::repeat_n(0.0f32, k));
                self.owed -= k;
            }
            if self.owed > 0 {
                // Noch kein Platz für die Stille: die neuen Daten gehen ebenfalls verloren.
                let lost = data.len();
                self.owed = self.owed.saturating_add(lost);
                self.dropped.fetch_add(lost as u64, Ordering::Relaxed);
                return 0;
            }
        }
        let n = data.len().min(self.producer.slots());
        if n > 0
            && let Ok(chunk) = self.producer.write_chunk_uninit(n)
        {
            chunk.fill_from_iter(data[..n].iter().copied());
        }
        let lost = data.len() - n;
        if lost > 0 {
            self.owed = self.owed.saturating_add(lost);
            self.dropped.fetch_add(lost as u64, Ordering::Relaxed);
        }
        n
    }
}

/// Wo die Aufnahme im Song beginnt und wie spät ihr erstes Sample ankam, vom ersten Eingabe
/// Callback gesetzt (nur Atomics, wartefrei) und von der Oberfläche nach dem Stopp gelesen.
#[derive(Debug, Default)]
pub struct StartMark {
    tick: AtomicU64,
    input_micros: AtomicU64,
    /// Wie weit der Ton bei diesem Callback hinter der Engine Position lag.
    lag_micros: AtomicU64,
    set: AtomicBool,
    /// Ob die Position schon beobachtet wurde, und wie lange sie da schon gestanden hatte.
    seen: AtomicBool,
    held_at_start: AtomicU64,
    /// Ob die Position seit Beginn der Aufnahme lief, und wie lange sie davor stand.
    rolled: AtomicBool,
    waited: AtomicU64,
}

impl StartMark {
    /// Legt Songposition, Eingabe Latenz und Ausgabe Lag (Mikrosekunden, siehe
    /// [`crate::latency`]) ab, nur beim ersten Mal.
    pub fn set_once(&self, tick: Option<u64>, input_micros: u64, lag_micros: u64) {
        if self.set.load(Ordering::Acquire) {
            return;
        }
        self.input_micros.store(input_micros, Ordering::Relaxed);
        self.lag_micros.store(lag_micros, Ordering::Relaxed);
        self.tick.store(tick.unwrap_or(u64::MAX), Ordering::Relaxed);
        self.set.store(true, Ordering::Release);
    }

    /// Ob der erste Callback Position und Latenz schon abgelegt hat.
    pub fn is_set(&self) -> bool {
        self.set.load(Ordering::Acquire)
    }

    /// Der Tick des ersten Callbacks, `None` solange er nicht gelesen werden konnte.
    pub fn tick(&self) -> Option<u64> {
        if !self.set.load(Ordering::Acquire) {
            return None;
        }
        Some(self.tick.load(Ordering::Relaxed)).filter(|&t| t != u64::MAX)
    }

    /// Ausgabe Lag in Mikrosekunden, `None` solange der erste Callback nicht lief.
    pub fn lag_micros(&self) -> Option<u64> {
        self.set
            .load(Ordering::Acquire)
            .then(|| self.lag_micros.load(Ordering::Relaxed))
    }

    /// Beobachtet die Position, bis sie läuft: die Datei wächst schon, während Vorzähler oder
    /// Laden sie noch halten. Der erste Aufruf gilt für den Anfang der Datei. `true`, sobald sie
    /// läuft, dann ändert sich nichts mehr. Nur Atomics, ein Schreiber.
    ///
    /// Solange sie steht, folgt [`Self::tick`] ihr (ein Sprung beim Warten zählt). Läuft sie dann,
    /// gilt der Tick, an dem der Lauf begann.
    pub fn observe(&self, motion: Motion) -> bool {
        if self.rolled.load(Ordering::Acquire) {
            return true;
        }
        let first = !self.seen.load(Ordering::Relaxed);
        if first {
            self.held_at_start.store(motion.held, Ordering::Relaxed);
            self.seen.store(true, Ordering::Release);
        }
        let tick = if motion.moving && !first {
            motion.from
        } else {
            motion.tick
        };
        self.tick.store(tick, Ordering::Relaxed);
        if motion.moving {
            let held = self.held_at_start.load(Ordering::Relaxed);
            self.waited
                .store(motion.held.saturating_sub(held), Ordering::Relaxed);
            self.rolled.store(true, Ordering::Release);
        }
        motion.moving
    }

    /// Frames der Engine, die die Datei vor dem Lauf der Position hat, `None`, wenn die Position
    /// noch nie lief. Ohne jede Beobachtung 0.
    pub fn waited_frames(&self) -> Option<u64> {
        if self.rolled.load(Ordering::Acquire) {
            Some(self.waited.load(Ordering::Relaxed))
        } else {
            (!self.seen.load(Ordering::Acquire)).then_some(0)
        }
    }

    /// Eingabe Latenz in Mikrosekunden, 0 ohne Angabe.
    pub fn input_micros(&self) -> u64 {
        if !self.set.load(Ordering::Acquire) {
            return 0;
        }
        self.input_micros.load(Ordering::Relaxed)
    }
}

/// Die Seite der Oberfläche: die laufende Aufnahme.
pub struct Recording {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    format: Format,
    peaks: PeakRx,
    thread: JoinHandle<Result<u64, String>>,
}

/// Ergebnis einer beendeten Aufnahme.
#[derive(Debug, PartialEq, Eq)]
pub struct Finished {
    /// Die geschriebene Datei.
    pub path: PathBuf,
    /// Geschriebene Frames.
    pub frames: u64,
    /// Verlorene Samples (Ring voll).
    pub dropped: u64,
}

/// Wie lange der Schreiber bei leerem Ring schläft.
const IDLE: Duration = Duration::from_millis(5);

/// Startet den Schreiber. `capacity` ist die Größe des Rings in Samples. Die Datei wird hier
/// angelegt, ein Fehler dabei kommt sofort zurück.
pub fn start(
    path: &Path,
    format: Format,
    capacity: usize,
) -> Result<(InputSink, Recording), String> {
    let spec = hound::WavSpec {
        channels: format.channels,
        sample_rate: format.sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let writer = hound::WavWriter::new(BufWriter::new(file), spec)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let (producer, consumer) = RingBuffer::<f32>::new(capacity.max(1));
    let dropped = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let channels = usize::from(format.channels.max(1));
    let (peak_tx, peaks) = live_peaks::channel(RING_PEAKS);
    let thread = {
        let stop = Arc::clone(&stop);
        std::thread::Builder::new()
            .name("arpeo-record".to_owned())
            .spawn(move || drain(consumer, writer, &stop, channels, peak_tx))
            .map_err(|e| format!("Schreiber startet nicht: {e}"))?
    };
    Ok((
        InputSink {
            producer,
            dropped: Arc::clone(&dropped),
            owed: 0,
        },
        Recording {
            path: path.to_owned(),
            stop,
            dropped,
            format,
            peaks,
            thread,
        },
    ))
}

/// Leert den Ring in die Datei, bis `stop` gesetzt und der Ring leer ist. Nach einem
/// Schreibfehler wird weiter geleert (und verworfen), damit der Ring nie dauerhaft voll steht.
fn drain(
    mut consumer: Consumer<f32>,
    mut writer: hound::WavWriter<BufWriter<File>>,
    stop: &AtomicBool,
    channels: usize,
    mut peak_tx: PeakTx,
) -> Result<u64, String> {
    let mut reducer = PeakReducer::new(channels, FRAMES_PER_PEAK);
    let mut samples = 0u64;
    let mut failure: Option<String> = None;
    loop {
        // `stop` vor dem Lesen laden: was danach im Ring liegt, ist vollständig.
        let stopping = stop.load(Ordering::Acquire);
        let n = consumer.slots();
        if n > 0
            && let Ok(chunk) = consumer.read_chunk(n)
        {
            if failure.is_none() {
                let (a, b) = chunk.as_slices();
                // Die Anzeige sieht, was ankam, auch wenn das Schreiben scheitert.
                reducer.feed(a, |p| {
                    peak_tx.push(p);
                });
                reducer.feed(b, |p| {
                    peak_tx.push(p);
                });
                for &s in a.iter().chain(b) {
                    if let Err(e) = writer.write_sample(s) {
                        failure = Some(e.to_string());
                        break;
                    }
                    samples += 1;
                }
            }
            chunk.commit_all();
        } else if stopping {
            break;
        } else {
            std::thread::sleep(IDLE);
        }
    }
    let closed = writer.finalize().map_err(|e| e.to_string());
    match (failure, closed) {
        (Some(e), _) | (None, Err(e)) => Err(e),
        (None, Ok(())) => Ok(samples / channels as u64),
    }
}

impl Recording {
    /// Das Format der Datei (Kanäle der Wahl, Rate des Streams).
    pub fn format(&self) -> Format {
        self.format
    }

    /// Hängt die seit dem letzten Aufruf berechneten Spitzenpaare ([`FRAMES_PER_PEAK`] Frames je
    /// Paar) an `out` und liefert, wie viele Paare verloren gingen, weil niemand sie abholte.
    pub fn drain_peaks(&mut self, out: &mut Vec<Peak>) -> u64 {
        self.peaks.drain_into(out)
    }

    /// Bisher verlorene Samples.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Beendet die Aufnahme: leert den Ring, schließt die Datei. Der Aufrufer sorgt dafür, dass
    /// der Eingabe Stream vorher gestoppt ist, sonst gehen späte Blöcke verloren.
    pub fn finish(self) -> Result<Finished, String> {
        self.stop.store(true, Ordering::Release);
        let frames = self
            .thread
            .join()
            .map_err(|_| "Schreiber abgestürzt".to_owned())??;
        Ok(Finished {
            path: self.path,
            frames,
            dropped: self.dropped.load(Ordering::Relaxed),
        })
    }
}

/// Ordner für Aufnahmen: `$XDG_DATA_HOME/arpeo/recordings`, sonst
/// `~/.local/share/arpeo/recordings`. Ein relativer oder leerer Wert gilt nicht.
pub fn recordings_dir(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let absolute = |v: Option<&OsStr>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(base.join("arpeo").join("recordings"))
}

/// Zielordner für Aufnahmen und Mitschnitte der Erfassung: `Audio Files` der Sitzung (ADR 0051,
/// [`crate::project_dirs`]), ohne Sitzung der alte globale Ordner ([`global_dir`]).
pub fn default_dir() -> Option<PathBuf> {
    crate::project_dirs::audio_dir_or(global_dir())
}

/// Der alte globale Ordner [`recordings_dir`] aus der Umgebung, nur noch Rückfall ohne Sitzung.
pub fn global_dir() -> Option<PathBuf> {
    recordings_dir(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Ein Dateiname `rec-<sekunden>.wav` in `dir`, der noch nicht existiert (sonst `-2`, `-3`).
pub fn unique_path(dir: &Path, unix_secs: u64) -> PathBuf {
    unique_path_named(dir, "rec", unix_secs)
}

/// Wie [`unique_path`] mit anderem Namensanfang, etwa `log-<sekunden>.wav`.
pub fn unique_path_named(dir: &Path, prefix: &str, unix_secs: u64) -> PathBuf {
    let first = dir.join(format!("{prefix}-{unix_secs}.wav"));
    if !first.exists() {
        return first;
    }
    (2u32..)
        .map(|n| dir.join(format!("{prefix}-{unix_secs}-{n}.wav")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::ffi::OsStr;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("arpeo-rec-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(path: &Path) -> (hound::WavSpec, Vec<f32>) {
        let mut r = hound::WavReader::open(path).unwrap();
        let spec = r.spec();
        (spec, r.samples::<f32>().map(Result::unwrap).collect())
    }

    #[test]
    fn the_start_mark_keeps_the_first_values_only() {
        let mark = StartMark::default();
        assert_eq!((mark.tick(), mark.input_micros()), (None, 0));
        mark.set_once(Some(960), 3_000, 7_000);
        mark.set_once(Some(2_000), 9_000, 1);
        assert_eq!((mark.tick(), mark.input_micros()), (Some(960), 3_000));
        assert_eq!(
            (mark.lag_micros(), StartMark::default().lag_micros()),
            (Some(7_000), None)
        );
        let unread = StartMark::default();
        unread.set_once(None, 4_000, 0);
        assert_eq!((unread.tick(), unread.input_micros()), (None, 4_000));
        assert!(!StartMark::default().is_set());
        assert!(mark.is_set() && unread.is_set());
    }

    #[test]
    fn written_wav_equals_pushed_samples() {
        let dir = tmp("equal");
        let path = dir.join("a.wav");
        let fmt = Format {
            channels: 2,
            sample_rate: 48_000,
        };
        let (mut sink, rec) = start(&path, fmt, 1024).unwrap();
        let all: Vec<f32> = (0..20_000).map(|i| (i as f32 * 0.001).sin()).collect();
        // Der Test ist ein Erzeuger, der wartet: er schreibt erst, wenn der Block hineinpasst,
        // nichts fällt weg.
        for block in all.chunks(256) {
            while sink.producer.slots() < block.len() {
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
            assert_eq!(sink.push(block), block.len());
        }
        let done = rec.finish().unwrap();
        let (spec, got) = read(&path);
        assert_eq!(spec.channels, 2);
        assert_eq!(spec.sample_rate, 48_000);
        assert_eq!(spec.sample_format, hound::SampleFormat::Float);
        assert_eq!(spec.bits_per_sample, 32);
        assert_eq!(got, all);
        assert_eq!(done.frames, 10_000);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Nimmt `data` eines Geräts mit `device_channels` Kanälen mit der Wahl `sel` auf und liest
    /// die Datei zurück.
    fn record_with(
        sel: crate::input_channels::InputChannels,
        device_channels: u16,
        data: &[f32],
        name: &str,
    ) -> (hound::WavSpec, Vec<f32>, u64) {
        use crate::input_channels::Extractor;
        let dir = tmp(name);
        let path = dir.join("c.wav");
        let mut ex = Extractor::new(sel, device_channels, 256);
        let fmt = Format {
            channels: ex.out_channels(),
            sample_rate: 48_000,
        };
        let (mut sink, rec) = start(&path, fmt, 4096).unwrap();
        ex.for_each_block(data, |b| {
            sink.push(b);
        });
        let done = rec.finish().unwrap();
        let (spec, got) = read(&path);
        let _ = std::fs::remove_dir_all(dir);
        (spec, got, done.frames)
    }

    #[test]
    fn a_mono_selection_writes_a_one_channel_wav_with_that_input() {
        use crate::input_channels::InputChannels;
        // Mikro auf Eingang 1, Eingang 2 stumm: kein halb leerer Stereo Clip.
        let data: Vec<f32> = (0..100).flat_map(|i| [i as f32 * 0.01, 0.0]).collect();
        let (spec, got, frames) = record_with(InputChannels::Mono(0), 2, &data, "mono1");
        assert_eq!(spec.channels, 1);
        assert_eq!(frames, 100);
        let want: Vec<f32> = (0..100).map(|i| i as f32 * 0.01).collect();
        assert_eq!(got, want);
        let (spec, got, _) = record_with(InputChannels::Mono(1), 2, &data, "mono2");
        assert_eq!(spec.channels, 1);
        assert!(got.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn a_stereo_selection_writes_a_two_channel_wav() {
        use crate::input_channels::InputChannels;
        let data: Vec<f32> = (0..50).flat_map(|i| [1.0, 2.0, i as f32, -1.0]).collect();
        let (spec, got, frames) = record_with(InputChannels::Stereo(2), 4, &data, "pair");
        assert_eq!(spec.channels, 2);
        assert_eq!(frames, 50);
        assert_eq!(got.len(), 100);
        assert_eq!((got[0], got[1], got[2], got[3]), (0.0, -1.0, 1.0, -1.0));
    }

    #[test]
    fn overrun_is_counted_when_writer_is_blocked() {
        let dir = tmp("overrun");
        // Der Ring ist winzig und wird in einem Stoß überfüllt, bevor der Schreiber helfen kann.
        let path = dir.join("b.wav");
        let fmt = Format {
            channels: 1,
            sample_rate: 44_100,
        };
        let (mut sink, rec) = start(&path, fmt, 8).unwrap();
        let taken = sink.push(&vec![0.5; 100_000]);
        assert!(taken <= 8);
        assert!(rec.dropped() > 0, "ein Stoß über die Ringgröße muss zählen");
        let done = rec.finish().unwrap();
        assert_eq!(done.dropped, 100_000 - taken as u64);
        let (_, got) = read(&path);
        assert_eq!(got.len() as u64, done.frames);
        assert!(got.iter().all(|s| *s == 0.5));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_loss_is_filled_with_silence_so_later_audio_keeps_its_place() {
        let dir = tmp("gap");
        let path = dir.join("g.wav");
        let fmt = Format {
            channels: 1,
            sample_rate: 48_000,
        };
        let (mut sink, rec) = start(&path, fmt, 8).unwrap();
        // 8 Samples passen, 12 gehen verloren, dann ist der Ring leer zu räumen.
        assert_eq!(sink.push(&[1.0; 20]), 8);
        // Schreiber abwarten, bis der Ring frei ist.
        while sink.producer.slots() < 8 {
            std::thread::sleep(Duration::from_millis(2));
        }
        // Zuerst die geschuldeten 12 Samples Stille (nur 8 passen), neue Daten gehen verloren.
        assert_eq!(sink.push(&[2.0; 4]), 0);
        while sink.producer.slots() < 8 {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(sink.push(&[2.0; 4]), 0, "der Rest der Stille kommt zuerst");
        while sink.producer.slots() < 8 {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(sink.push(&[3.0; 4]), 4);
        let done = rec.finish().unwrap();
        let (_, got) = read(&path);
        assert_eq!(got.len() as u64, done.frames);
        // 8 Daten + 12 Lücke + 4 + 4 verlorene (zu Stille) + 4 Daten = 32, die Position der
        // letzten Daten ist die der Zeitleiste: Samples 28..32.
        assert_eq!(&got[28..], &[3.0; 4]);
        assert!(got[8..28].iter().all(|s| *s == 0.0));
        assert_eq!(got.len(), 32);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_writer_publishes_peaks_for_the_live_view() {
        use crate::live_peaks::{FRAMES_PER_PEAK, Peak};
        let dir = tmp("peaks");
        let path = dir.join("p.wav");
        let fmt = Format {
            channels: 1,
            sample_rate: 48_000,
        };
        let (mut sink, mut rec) = start(&path, fmt, 1 << 16).unwrap();
        assert_eq!(rec.format(), fmt);
        // Zwei volle Fenster: erst leise, dann laut, dazu ein angebrochenes.
        let mut data = vec![0.25; FRAMES_PER_PEAK];
        data.extend(std::iter::repeat_n(-0.75, FRAMES_PER_PEAK));
        data.extend([0.9; 10]);
        sink.push(&data);
        let mut got = Vec::new();
        let mut lost = 0;
        for _ in 0..400 {
            lost += rec.drain_peaks(&mut got);
            if got.len() >= 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(lost, 0);
        assert_eq!(
            got,
            [
                Peak {
                    min: 0.25,
                    max: 0.25
                },
                Peak {
                    min: -0.75,
                    max: -0.75
                }
            ]
        );
        rec.finish().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn start_fails_for_a_missing_folder() {
        let fmt = Format {
            channels: 1,
            sample_rate: 44_100,
        };
        let bad = Path::new("/nonexistent-rustdaw-dir/x.wav");
        assert!(start(bad, fmt, 64).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn recordings_dir_prefers_absolute_xdg_then_home() {
        let d = recordings_dir(Some(OsStr::new("/x/data")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(d, PathBuf::from("/x/data/arpeo/recordings"));
        let d = recordings_dir(Some(OsStr::new("rel")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(d, PathBuf::from("/h/.local/share/arpeo/recordings"));
        let d = recordings_dir(Some(OsStr::new("")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(d, PathBuf::from("/h/.local/share/arpeo/recordings"));
        assert_eq!(recordings_dir(None, None), None);
    }

    #[test]
    fn unique_path_skips_existing_files() {
        let dir = tmp("unique");
        assert_eq!(unique_path(&dir, 7), dir.join("rec-7.wav"));
        std::fs::write(dir.join("rec-7.wav"), b"").unwrap();
        assert_eq!(unique_path(&dir, 7), dir.join("rec-7-2.wav"));
        std::fs::write(dir.join("rec-7-2.wav"), b"").unwrap();
        assert_eq!(unique_path(&dir, 7), dir.join("rec-7-3.wav"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
