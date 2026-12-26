//! Audio Logger: schneidet die letzten Minuten des Master Ausgangs mit (ADR 0030).
//!
//! Ein eigener Thread leert den zweiten Abgriff der Engine ([`MasterTap`], `take_capture_tap`)
//! in einen vorab angelegten Ringpuffer ([`History`]). "Sichern" schreibt dessen Inhalt in eine
//! WAV. Der Audio Thread kennt nur den Ring des Abgriffs, alles Weitere (Speicher, Datei) liegt
//! in diesem Thread.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use rustdaw_engine::MasterTap;

use crate::record;
use crate::take_feed::TakeFeed;

/// Kürzester Mitschnitt in Minuten.
pub const MIN_MINUTES: u32 = 1;
/// Längster Mitschnitt in Minuten (30 Minuten stereo bei 48 kHz sind rund 330 MB).
pub const MAX_MINUTES: u32 = 30;
/// Wie oft der Thread den Abgriff leert. Der Ring fasst über eine Sekunde.
const DRAIN_INTERVAL: Duration = Duration::from_millis(50);
/// Frames je Lesen aus dem Abgriff und je Schreiben in die Datei.
const CHUNK_FRAMES: usize = 8192;

/// Ringpuffer fester Größe für verschachtelte Stereo Frames, die letzten `capacity` Frames.
#[derive(Debug)]
pub struct History {
    buf: Vec<f32>,
    /// Nächste Schreibstelle in Samples.
    head: usize,
    /// Gültige Samples, höchstens `buf.len()`.
    filled: usize,
}

impl History {
    /// Ring für `frames` Stereo Frames, der Speicher wird hier angelegt.
    pub fn new(frames: usize) -> Self {
        Self {
            buf: vec![0.0; 2 * frames.max(1)],
            head: 0,
            filled: 0,
        }
    }

    /// Vergisst alles, der Speicher bleibt.
    pub fn clear(&mut self) {
        self.head = 0;
        self.filled = 0;
    }

    /// Hängt verschachtelte Samples an. Was nicht mehr hineinpasst, verdrängt das Älteste. Ein
    /// ungerades letztes Sample wird ignoriert.
    pub fn push(&mut self, data: &[f32]) {
        let cap = self.buf.len();
        let data = data.get(..data.len() & !1).unwrap_or_default();
        // Ist der Block größer als der Ring, zählt nur sein Ende.
        let data = data
            .get(data.len().saturating_sub(cap)..)
            .unwrap_or_default();
        let first = data.len().min(cap - self.head);
        let (a, b) = data.split_at(first);
        if let Some(dst) = self.buf.get_mut(self.head..self.head + a.len()) {
            dst.copy_from_slice(a);
        }
        if let Some(dst) = self.buf.get_mut(..b.len()) {
            dst.copy_from_slice(b);
        }
        self.head = (self.head + data.len()) % cap;
        self.filled = (self.filled + data.len()).min(cap);
    }

    /// Frames im Ring.
    pub fn frames(&self) -> usize {
        self.filled / 2
    }

    /// Der Inhalt vom ältesten zum neuesten Sample, in zwei Stücken.
    pub fn slices(&self) -> (&[f32], &[f32]) {
        let cap = self.buf.len();
        let start = (self.head + cap - self.filled) % cap;
        if start + self.filled <= cap {
            (
                self.buf.get(start..start + self.filled).unwrap_or_default(),
                &[],
            )
        } else {
            (
                self.buf.get(start..).unwrap_or_default(),
                self.buf.get(..self.head).unwrap_or_default(),
            )
        }
    }
}

/// Die Mitschnitt Logik ohne Thread, damit sie sich Schritt für Schritt testen lässt.
#[derive(Default)]
pub struct CaptureCore {
    tap: Option<MasterTap>,
    /// Gewünschte Minuten, 0 ist aus.
    minutes: u32,
    history: Option<History>,
    /// Die laufende Aufnahme des Masters: Seite des Abgriffs und Schreiber.
    /// Vorlauf und laufende Aufnahme des Masters.
    feed: TakeFeed,
    rate: u32,
    buf: Vec<f32>,
}

impl CaptureCore {
    /// Ein Mitschnitt ohne Abgriff und ohne Speicher (aus).
    pub fn new() -> Self {
        Self {
            buf: vec![0.0; 2 * CHUNK_FRAMES],
            ..Self::default()
        }
    }

    /// Schaltet den Mitschnitt auf `minutes` (0 ist aus und gibt den Speicher frei). Eine
    /// Änderung legt den Ring neu an, das Bisherige geht verloren.
    pub fn set_minutes(&mut self, minutes: u32) {
        let minutes = if minutes == 0 {
            0
        } else {
            minutes.clamp(MIN_MINUTES, MAX_MINUTES)
        };
        if minutes != self.minutes {
            self.minutes = minutes;
            self.rebuild();
        }
    }

    /// Nimmt den Abgriff einer neuen Engine, mit deren Rate. Der Ring beginnt von vorn.
    pub fn attach(&mut self, mut tap: MasterTap) {
        while tap.read(&mut self.buf) == CHUNK_FRAMES {}
        self.feed.reset(tap.next_frame());
        // `as` sättigt, die Rate der Engine ist immer endlich und positiv.
        self.rate = tap.sample_rate().round() as u32;
        self.tap = Some(tap);
        self.rebuild();
    }

    fn rebuild(&mut self) {
        self.history = (self.minutes > 0 && self.tap.is_some()).then(|| {
            let frames = u64::from(self.minutes) * 60 * u64::from(self.rate);
            History::new(usize::try_from(frames).unwrap_or(usize::MAX / 4))
        });
    }

    /// Frames, die der Mitschnitt gerade hält.
    pub fn frames(&self) -> usize {
        self.history.as_ref().map_or(0, History::frames)
    }

    /// Rate der Frames in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Leert den Abgriff in den Ring (oder verwirft, solange der Mitschnitt aus ist). Liefert die
    /// gelesenen Frames.
    pub fn step(&mut self) -> usize {
        let Some(tap) = &mut self.tap else {
            return 0;
        };
        let mut total = 0;
        loop {
            let n = tap.read(&mut self.buf);
            if let Some(frames) = self.buf.get(..2 * n) {
                if let Some(history) = &mut self.history {
                    history.push(frames);
                }
                self.feed.push(frames);
            }
            total += n;
            if n < CHUNK_FRAMES {
                self.feed.resync(tap.next_frame());
                return total;
            }
        }
    }

    /// Beginnt eine Aufnahme des Masters nach `path` (ADR 0030, Resampling): ab dem Frame `from`
    /// (`PositionReader::anchor` der Engine) landen alle Frames des Abgriffs auch in der Datei,
    /// unabhängig vom Audio Logger. Läuft schon eine, bleibt sie und der Aufruf ist ein Fehler.
    pub fn start_take(&mut self, path: &Path, from: u64) -> Result<(), String> {
        if self.feed.taking() {
            return Err("Aufnahme des Masters läuft schon".to_owned());
        }
        if self.tap.is_none() {
            return Err("kein Abgriff des Masters".to_owned());
        }
        let format = record::Format {
            channels: 2,
            sample_rate: self.rate,
        };
        // Zwei Sekunden Puffer für einen blockierten Schreiber, wie bei der Aufnahme vom Eingang.
        // Der Vorlauf des Zulaufs passt ganz hinein.
        let capacity = (self.rate as usize).saturating_mul(4);
        let (sink, recording) = record::start(path, format, capacity)?;
        self.step();
        self.feed.begin(sink, recording, from);
        Ok(())
    }

    /// Ob eine Aufnahme des Masters läuft.
    pub fn taking(&self) -> bool {
        self.feed.taking()
    }

    /// Beendet die Aufnahme: leert den Abgriff ein letztes Mal und schließt die Datei.
    pub fn finish_take(&mut self) -> Result<record::Finished, String> {
        self.step();
        self.feed.finish()
    }

    /// Schreibt den Ring als 32 Bit Float WAV nach `path` und liefert die Frames. Währenddessen
    /// geht der Abgriff weiter in einen Zwischenspeicher, damit der Ring der Engine nicht
    /// überläuft. Ohne Mitschnitt oder ohne Frames ist das ein Fehler.
    pub fn save(&mut self, path: &Path) -> Result<u64, String> {
        self.step();
        let history = self
            .history
            .take()
            .ok_or_else(|| "Audio Logger ist aus".to_owned())?;
        let mut pending: Vec<f32> = Vec::new();
        let result = if history.frames() == 0 {
            Err("Audio Logger hat noch nichts mitgeschnitten".to_owned())
        } else {
            self.write_wav(path, &history, &mut pending)
        };
        self.history = Some(history);
        if let Some(history) = &mut self.history {
            history.push(&pending);
        }
        result
    }

    fn write_wav(
        &mut self,
        path: &Path,
        history: &History,
        pending: &mut Vec<f32>,
    ) -> Result<u64, String> {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: self.rate,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let fail = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let file = File::create(path).map_err(|e| fail(&e))?;
        let mut writer = hound::WavWriter::new(BufWriter::new(file), spec).map_err(|e| fail(&e))?;
        let (a, b) = history.slices();
        for chunk in a.chunks(2 * CHUNK_FRAMES).chain(b.chunks(2 * CHUNK_FRAMES)) {
            for &s in chunk {
                writer.write_sample(s).map_err(|e| fail(&e))?;
            }
            // Lange Platte, kurzer Ring: nebenher weiter leeren.
            if let Some(tap) = &mut self.tap {
                loop {
                    let n = tap.read(&mut self.buf);
                    if let Some(frames) = self.buf.get(..2 * n) {
                        pending.extend_from_slice(frames);
                        self.feed.push(frames);
                    }
                    if n < CHUNK_FRAMES {
                        self.feed.resync(tap.next_frame());
                        break;
                    }
                }
            }
        }
        writer.finalize().map_err(|e| fail(&e))?;
        Ok(history.frames() as u64)
    }
}

/// Eine gesicherte Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct Saved {
    /// Die geschriebene WAV.
    pub path: PathBuf,
    /// Geschriebene Frames.
    pub frames: u64,
    /// Rate in Hz.
    pub sample_rate: u32,
}

enum Msg {
    Attach(MasterTap),
    Minutes(u32),
    Save(PathBuf),
    StartTake(PathBuf, u64),
    StopTake,
}

/// Der Thread des Audio Loggers. Mit dem Drop endet er (Drop wartet höchstens eine Runde).
#[derive(Debug)]
pub struct CaptureWorker {
    tx: Option<Sender<Msg>>,
    done: Receiver<Result<Saved, String>>,
    takes: Receiver<Result<record::Finished, String>>,
    thread: Option<JoinHandle<()>>,
}

impl CaptureWorker {
    /// Startet den Thread mit `minutes` (0 ist aus) und, falls gegeben, dem Abgriff.
    pub fn spawn(minutes: u32, tap: Option<MasterTap>) -> std::io::Result<Self> {
        let (tx, rx) = channel::<Msg>();
        let (done_tx, done) = channel();
        let (takes_tx, takes) = channel();
        let mut core = CaptureCore::new();
        core.set_minutes(minutes);
        if let Some(tap) = tap {
            core.attach(tap);
        }
        let thread = std::thread::Builder::new()
            .name("arpeo-capture".into())
            .spawn(move || {
                loop {
                    match rx.recv_timeout(DRAIN_INTERVAL) {
                        Ok(Msg::Attach(tap)) => core.attach(tap),
                        Ok(Msg::Minutes(m)) => core.set_minutes(m),
                        Ok(Msg::Save(dir)) => {
                            let _ = done_tx.send(save_in(&mut core, &dir));
                        }
                        Ok(Msg::StartTake(dir, from)) => {
                            if let Err(why) = start_take_in(&mut core, &dir, from) {
                                let _ = takes_tx.send(Err(why));
                            }
                        }
                        Ok(Msg::StopTake) => {
                            if core.taking() {
                                let _ = takes_tx.send(core.finish_take());
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    core.step();
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            done,
            takes,
            thread: Some(thread),
        })
    }

    fn send(&self, msg: Msg) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(msg);
        }
    }

    /// Mitschnitt des Abgriffs einer neuen Engine.
    pub fn attach(&self, tap: MasterTap) {
        self.send(Msg::Attach(tap));
    }

    /// Stellt die Länge um (0 ist aus).
    pub fn set_minutes(&self, minutes: u32) {
        self.send(Msg::Minutes(minutes));
    }

    /// Bittet um eine WAV im Ordner `dir`. Das Ergebnis kommt über [`Self::take_saved`].
    pub fn save(&self, dir: PathBuf) {
        self.send(Msg::Save(dir));
    }

    /// Beginnt eine Aufnahme des Masters ab dem Frame `from` in eine neue WAV im Ordner `dir`.
    /// Ein Fehler kommt über [`Self::take_takes`].
    pub fn start_take(&self, dir: PathBuf, from: u64) {
        self.send(Msg::StartTake(dir, from));
    }

    /// Beendet die Aufnahme des Masters. Das Ergebnis kommt über [`Self::take_takes`].
    pub fn stop_take(&self) {
        self.send(Msg::StopTake);
    }

    /// Die seit dem letzten Aufruf beendeten Aufnahmen des Masters (oder ihre Fehler).
    pub fn take_takes(&self) -> Vec<Result<record::Finished, String>> {
        self.takes.try_iter().collect()
    }

    /// Die seit dem letzten Aufruf fertigen Sicherungen, in Reihenfolge der Bitten.
    pub fn take_saved(&self) -> Vec<Result<Saved, String>> {
        self.done.try_iter().collect()
    }
}

impl Drop for CaptureWorker {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn start_take_in(core: &mut CaptureCore, dir: &Path, from: u64) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    core.start_take(&record::unique_path_named(dir, "resample", secs), from)
}

fn save_in(core: &mut CaptureCore, dir: &Path) -> Result<Saved, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let path = crate::record::unique_path_named(dir, "log", secs);
    let frames = core.save(&path)?;
    Ok(Saved {
        path,
        frames,
        sample_rate: core.sample_rate(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(from: usize, frames: usize) -> Vec<f32> {
        (from * 2..(from + frames) * 2).map(|i| i as f32).collect()
    }

    fn all(h: &History) -> Vec<f32> {
        let (a, b) = h.slices();
        a.iter().chain(b).copied().collect()
    }

    #[test]
    fn an_empty_ring_has_no_frames() {
        let h = History::new(8);
        assert_eq!(h.frames(), 0);
        assert!(all(&h).is_empty());
    }

    #[test]
    fn it_keeps_everything_until_full_in_order() {
        let mut h = History::new(8);
        h.push(&ramp(0, 3));
        h.push(&ramp(3, 2));
        assert_eq!(h.frames(), 5);
        assert_eq!(all(&h), ramp(0, 5));
    }

    #[test]
    fn it_keeps_the_newest_frames_when_it_wraps() {
        let mut h = History::new(4);
        h.push(&ramp(0, 3));
        h.push(&ramp(3, 3));
        assert_eq!(h.frames(), 4);
        assert_eq!(all(&h), ramp(2, 4));
        h.push(&ramp(6, 1));
        assert_eq!(all(&h), ramp(3, 4));
    }

    #[test]
    fn a_block_larger_than_the_ring_keeps_its_tail() {
        let mut h = History::new(4);
        h.push(&ramp(0, 2));
        h.push(&ramp(2, 10));
        assert_eq!(h.frames(), 4);
        assert_eq!(all(&h), ramp(8, 4));
    }

    #[test]
    fn an_odd_trailing_sample_is_ignored() {
        let mut h = History::new(4);
        h.push(&[1.0, 2.0, 3.0]);
        assert_eq!(all(&h), vec![1.0, 2.0]);
    }

    use rustdaw_engine::{Command, Engine, demo_engine};

    const SR: f32 = 48_000.0;

    fn busy_engine() -> (Engine, MasterTap) {
        let (mut e, mut tx) = demo_engine(SR);
        tx.send(Command::SetBpm(240.0)).unwrap();
        for track in 0..3 {
            for step in 0..16 {
                tx.send(Command::SetStep {
                    track,
                    step,
                    on: step % 2 == 0,
                })
                .unwrap();
            }
        }
        tx.send(Command::Play).unwrap();
        let tap = e.take_capture_tap().unwrap();
        (e, tap)
    }

    fn render(e: &mut Engine, seconds: f32) -> Vec<f32> {
        let mut out = vec![0.0f32; 2 * (seconds * SR) as usize];
        for block in out.chunks_mut(2 * 512) {
            e.render(block);
        }
        out
    }

    fn latency(e: &Engine) -> u64 {
        e.latency_samples() as u64
    }

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("arpeo-cap-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(path: &Path) -> (hound::WavSpec, Vec<f32>) {
        let mut r = hound::WavReader::open(path).unwrap();
        (r.spec(), r.samples::<f32>().map(Result::unwrap).collect())
    }

    #[test]
    fn it_is_off_without_minutes_and_keeps_nothing() {
        let (mut e, tap) = busy_engine();
        let mut core = CaptureCore::new();
        core.attach(tap);
        render(&mut e, 0.2);
        assert!(core.step() > 0);
        assert_eq!(core.frames(), 0);
        let dir = tmp("off");
        assert!(core.save(&dir.join("a.wav")).is_err());
        assert!(!dir.join("a.wav").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_saved_wav_is_the_tail_of_the_engine_output() {
        let (mut e, tap) = busy_engine();
        let mut core = CaptureCore::new();
        core.set_minutes(1);
        core.attach(tap);
        assert_eq!(core.sample_rate(), 48_000);
        let mut out = Vec::new();
        // 70 s in Stücken zu 0,2 s: die Minute ist voll, die ersten 10 s sind verdrängt.
        for _ in 0..350 {
            out.extend(render(&mut e, 0.2));
            core.step();
        }
        let tail = &out[out.len() - 2 * 60 * 48_000..];
        assert!(tail.iter().any(|s| s.abs() > 0.05), "der Lauf klingt");
        assert_eq!(core.frames(), 60 * 48_000);
        let dir = tmp("tail");
        let path = dir.join("a.wav");
        assert_eq!(core.save(&path), Ok(60 * 48_000));
        let (spec, got) = read(&path);
        assert_eq!((spec.channels, spec.sample_rate), (2, 48_000));
        assert_eq!(spec.sample_format, hound::SampleFormat::Float);
        assert!(
            got.iter()
                .zip(tail)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
        assert_eq!(got.len(), tail.len());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn saving_keeps_the_ring_and_what_arrived_meanwhile_is_not_lost() {
        let (mut e, tap) = busy_engine();
        let mut core = CaptureCore::new();
        core.set_minutes(1);
        core.attach(tap);
        let out = render(&mut e, 0.5);
        let dir = tmp("keep");
        core.save(&dir.join("a.wav")).unwrap();
        assert_eq!(core.frames(), out.len() / 2);
        let more = render(&mut e, 0.5);
        core.step();
        assert_eq!(core.frames(), (out.len() + more.len()) / 2);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn switching_the_length_or_the_engine_starts_over() {
        let (mut e, tap) = busy_engine();
        let mut core = CaptureCore::new();
        core.set_minutes(5);
        core.attach(tap);
        render(&mut e, 0.2);
        core.step();
        assert!(core.frames() > 0);
        core.set_minutes(5);
        assert!(core.frames() > 0, "gleiche Länge lässt den Ring in Ruhe");
        core.set_minutes(1);
        assert_eq!(core.frames(), 0);
        core.set_minutes(0);
        assert!(core.history.is_none());
        core.set_minutes(999);
        assert_eq!(core.minutes, MAX_MINUTES);
    }

    #[test]
    fn the_worker_saves_on_request_and_reports_errors() {
        let (mut e, tap) = busy_engine();
        let worker = CaptureWorker::spawn(1, Some(tap)).unwrap();
        render(&mut e, 0.5);
        let dir = tmp("worker").join("sub");
        let until = std::time::Instant::now() + Duration::from_secs(10);
        let saved = loop {
            worker.save(dir.clone());
            std::thread::sleep(Duration::from_millis(100));
            if let Some(r) = worker.take_saved().into_iter().next()
                && (r.is_ok() || std::time::Instant::now() > until)
            {
                break r;
            }
        };
        let saved = saved.unwrap();
        assert!(saved.path.starts_with(&dir) && saved.frames > 0);
        assert_eq!(saved.sample_rate, 48_000);
        worker.set_minutes(0);
        std::thread::sleep(Duration::from_millis(150));
        worker.save(dir.clone());
        std::thread::sleep(Duration::from_millis(150));
        assert!(matches!(worker.take_saved().as_slice(), [Err(_)]));
        drop(worker);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_master_take_is_the_exact_output_even_with_the_logger_off() {
        let (mut e, tap) = busy_engine();
        let mut core = CaptureCore::new();
        core.attach(tap);
        let dir = tmp("take");
        let path = dir.join("t.wav");
        assert!(!core.taking());
        core.start_take(&path, latency(&e)).unwrap();
        assert!(core.taking());
        let mut out = Vec::new();
        // Zusammen unter zwei Sekunden: so viel fasst der Puffer, auch wenn der Schreiber auf einer
        // vollen Maschine nie an die Reihe kommt.
        for _ in 0..9 {
            out.extend(render(&mut e, 0.2));
            core.step();
        }
        // Der letzte Block liegt noch im Ring des Abgriffs, `finish_take` leert ihn.
        out.extend(render(&mut e, 0.1));
        let done = core.finish_take().unwrap();
        assert!(!core.taking());
        assert_eq!((done.path.as_path(), done.dropped), (path.as_path(), 0));
        // Die ersten Frames sind noch die Stille des Begrenzers vor dem Startpunkt.
        let out = &out[2 * latency(&e) as usize..];
        assert_eq!(done.frames as usize, out.len() / 2);
        let (spec, got) = read(&path);
        assert_eq!((spec.channels, spec.sample_rate), (2, 48_000));
        assert!(out.iter().any(|s| s.abs() > 0.05), "der Lauf klingt");
        assert!(got.iter().zip(out).all(|(a, b)| a.to_bits() == b.to_bits()));
        assert_eq!(core.frames(), 0, "der Logger blieb aus");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_master_take_starts_at_the_requested_frame_however_late_it_is_handled() {
        // Wie weit der Capture Thread beim Start hinterher ist: gar nicht geleert, oder er hat
        // die Frames nach der Bitte schon abgeholt.
        for (name, drained) in [("late", false), ("drained", true)] {
            let (mut e, tap) = busy_engine();
            let position = e.position();
            let mut core = CaptureCore::new();
            core.attach(tap);
            let mut out = render(&mut e, 0.2);
            core.step();
            // Die Bitte: Tick und Frame aus demselben Stand der Engine.
            let from = position.anchor().frame;
            out.extend(render(&mut e, 0.2));
            if drained {
                core.step();
            }
            let dir = tmp(name);
            let path = dir.join("t.wav");
            core.start_take(&path, from).unwrap();
            out.extend(render(&mut e, 0.2));
            let done = core.finish_take().unwrap();
            let want = &out[2 * from as usize..];
            let (_, got) = read(&path);
            assert_eq!(
                (done.frames as usize, got.len()),
                (want.len() / 2, want.len()),
                "{name}"
            );
            assert!(
                got.iter()
                    .zip(want)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{name}"
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_master_take_and_the_logger_see_the_same_frames() {
        let (mut e, tap) = busy_engine();
        let mut core = CaptureCore::new();
        core.set_minutes(1);
        core.attach(tap);
        let dir = tmp("both");
        core.start_take(&dir.join("t.wav"), 0).unwrap();
        render(&mut e, 0.5);
        core.step();
        let frames = core.frames();
        assert!(frames > 0);
        assert_eq!(core.finish_take().unwrap().frames as usize, frames);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_worker_records_a_take_between_start_and_stop() {
        let (mut e, tap) = busy_engine();
        let worker = CaptureWorker::spawn(0, Some(tap)).unwrap();
        let dir = tmp("wtake");
        let from = latency(&e);
        // Ohne zu warten: der Start gilt ab `from`, egal wann der Thread ihn bearbeitet.
        worker.start_take(dir.clone(), from);
        render(&mut e, 0.3);
        worker.stop_take();
        let until = std::time::Instant::now() + Duration::from_secs(10);
        let done = loop {
            if let Some(r) = worker.take_takes().into_iter().next() {
                break r;
            }
            assert!(std::time::Instant::now() < until, "Zeit abgelaufen");
            std::thread::sleep(Duration::from_millis(10));
        };
        let done = done.unwrap();
        assert_eq!(done.frames, (0.3 * 48_000.0) as u64 - from);
        assert!(done.path.starts_with(&dir));
        assert!(
            done.path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("resample-")
        );
        // Zweimal stoppen ist harmlos, ein Start ohne Ordner meldet den Fehler.
        worker.stop_take();
        let file = dir.join("datei");
        std::fs::write(&file, b"").unwrap();
        worker.start_take(file.join("kein-ordner"), 0);
        std::thread::sleep(Duration::from_millis(200));
        assert!(matches!(worker.take_takes().as_slice(), [Err(_)]));
        drop(worker);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_take_needs_a_tap_and_a_writable_path_and_finish_without_start_fails() {
        let mut core = CaptureCore::new();
        let dir = tmp("bad");
        assert!(
            core.start_take(&dir.join("a.wav"), 0).is_err(),
            "kein Abgriff"
        );
        assert!(core.finish_take().is_err());
        let (_e, tap) = busy_engine();
        core.attach(tap);
        assert!(core.start_take(&dir.join("no/such/a.wav"), 0).is_err());
        assert!(!core.taking());
        let _ = std::fs::remove_dir_all(dir);
    }
}
