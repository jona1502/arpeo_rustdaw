//! Lautheit des Masters (LUFS, True Peak) ausserhalb des Audio Threads.
//!
//! Die Engine schreibt ihren Ausgang in einen Ring ([`MasterTap`], siehe `engine::tap`). Ein
//! eigener Messthread ([`LoudnessWorker`]) leert ihn alle [`DRAIN_INTERVAL`] und misst mit
//! [`LiveLoudness`] aus `analysis` (ebur128). Die Ergebnisse stehen lock frei in Atomics, jeder
//! Thread liest sie ueber einen [`LoudnessReader`]. Der Oberflaechen Thread rechnet also nichts
//! und der Audio Thread wartet auf nichts.
//!
//! * **Zuruecksetzen.** Die integrierte Lautheit und der True Peak gelten seit dem letzten
//!   Zuruecksetzen. `BridgeCore` setzt zurueck bei `Play` aus dem Stop, bei `Seek` und beim
//!   Wechsel der Engine (`adopt`, etwa nach einer anderen Rate). Der Wunsch geht ueber einen
//!   Zaehler ([`LoudnessReader::request_reset`]), der Messthread fuehrt ihn bei seiner naechsten
//!   Leerung aus, vor den neuen Frames. Frames, die schon im Ring lagen, zaehlen danach mit,
//!   das sind hoechstens [`DRAIN_INTERVAL`] Audio plus ein Puffer des Geraets (die Engine
//!   uebernimmt den Befehl erst mit dem naechsten Callback). Kurzzeit (3 s) und Momentan
//!   Lautheit (400 ms) lesen nach dem Zuruecksetzen so lange zu niedrig, bis ihr Fenster
//!   wieder gefuellt ist.
//! * **Spaeter Start.** Was im Ring liegt, wenn ein Abgriff angehaengt wird, ist alt (der Ring
//!   laeuft voll, solange niemand misst). [`LoudnessCore::attach`] verwirft es und zaehlt
//!   verworfene Frames erst ab dann.
//! * **Ein Schreiber.** Werte veroeffentlicht nur der eine [`LoudnessCore`] je Leser, deshalb
//!   kann ihn nur die app anlegen. Lesen ist lock frei, kann aber kurz kreisen oder die
//!   Zeitscheibe abgeben, wenn es in einen Schreibvorgang geraet.
//! * **Oberflaeche.** Der Master Kanal im Vollbild Mixer liest die Werte ueber den Port
//!   `rustdaw_ui::master_loudness::MasterLoudness`, den `loudness_port::UiLoudness` (Feature
//!   `gui`) mit einem [`LoudnessReader`] umsetzt (siehe ADR 0004, Nachtrag Master Lautheit).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering, fence};
use std::time::Duration;

use rustdaw_analysis::{LiveLoudness, LiveReading};
use rustdaw_engine::MasterTap;

/// Abstand zweier Leerungen des Rings im Messthread.
pub const DRAIN_INTERVAL: Duration = Duration::from_millis(20);

/// Frames, die der Messthread je Lesen aus dem Ring holt.
const READ_FRAMES: usize = 4096;

/// Lautheit des Masters. Werte ohne Messung sind `f64::NEG_INFINITY`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoudnessReading {
    /// Integrierte Lautheit (LUFS I) seit dem letzten Zuruecksetzen.
    pub integrated_lufs: f64,
    /// Kurzzeit Lautheit (LUFS S, 3 s).
    pub short_term_lufs: f64,
    /// Momentan Lautheit (LUFS M, 400 ms).
    pub momentary_lufs: f64,
    /// Groesster True Peak seit dem letzten Zuruecksetzen in dBTP.
    pub true_peak_dbtp: f64,
    /// Frames, die die Engine verworfen hat, weil der Ring voll war (seit dem Anhaengen ihres
    /// Abgriffs an die Messung).
    pub dropped_frames: u64,
}

impl LoudnessReading {
    /// Ob noch nichts gemessen ist (alle Lautheiten und der True Peak ohne Wert). Die Zahl der
    /// verworfenen Frames zaehlt dabei nicht.
    pub fn is_unmeasured(&self) -> bool {
        [
            self.integrated_lufs,
            self.short_term_lufs,
            self.momentary_lufs,
            self.true_peak_dbtp,
        ]
        .iter()
        .all(|&v| v == f64::NEG_INFINITY)
    }

    /// Ergebnis ohne Messung.
    pub const NONE: Self = Self {
        integrated_lufs: f64::NEG_INFINITY,
        short_term_lufs: f64::NEG_INFINITY,
        momentary_lufs: f64::NEG_INFINITY,
        true_peak_dbtp: f64::NEG_INFINITY,
        dropped_frames: 0,
    };
}

/// Die geteilten Werte: ein Seqlock ueber die Messwerte und der Zaehler der Rueckstellwuensche.
#[derive(Debug)]
struct Shared {
    /// Gerade: Ruhe, ungerade: der Messthread schreibt.
    seq: AtomicU32,
    /// `f64::to_bits` von integriert, Kurzzeit, Momentan, True Peak.
    values: [AtomicU64; 4],
    dropped: AtomicU64,
    /// Anzahl der Rueckstellwuensche bisher.
    resets: AtomicU64,
}

/// Lesezugriff auf die Lautheit, fuer jeden Thread. Klonen kopiert nur den `Arc`.
#[derive(Debug, Clone)]
pub struct LoudnessReader {
    shared: Arc<Shared>,
}

impl Default for Shared {
    fn default() -> Self {
        let none = LoudnessReading::NONE.integrated_lufs.to_bits();
        Self {
            seq: AtomicU32::new(0),
            values: std::array::from_fn(|_| AtomicU64::new(none)),
            dropped: AtomicU64::new(0),
            resets: AtomicU64::new(0),
        }
    }
}

impl Default for LoudnessReader {
    fn default() -> Self {
        Self::new()
    }
}

impl LoudnessReader {
    /// Ein Leser ohne Messung, liefert [`LoudnessReading::NONE`], bis ein [`LoudnessCore`] auf
    /// ihm misst.
    pub fn new() -> Self {
        Self {
            shared: Arc::default(),
        }
    }

    /// Die zuletzt veroeffentlichten Werte, immer ein zusammengehoeriger Satz.
    ///
    /// Gerät der Leser mitten in einen Schreibvorgang, versucht er es erneut und gibt nach
    /// einigen Versuchen seine Zeitscheibe ab, damit ein verdraengter Messthread fertig wird.
    pub fn read(&self) -> LoudnessReading {
        let s = &*self.shared;
        let mut tries = 0u32;
        loop {
            let before = s.seq.load(Ordering::Acquire);
            if before.is_multiple_of(2) {
                let [i, st, m, tp] = &s.values;
                let reading = LoudnessReading {
                    integrated_lufs: f64::from_bits(i.load(Ordering::Relaxed)),
                    short_term_lufs: f64::from_bits(st.load(Ordering::Relaxed)),
                    momentary_lufs: f64::from_bits(m.load(Ordering::Relaxed)),
                    true_peak_dbtp: f64::from_bits(tp.load(Ordering::Relaxed)),
                    dropped_frames: s.dropped.load(Ordering::Relaxed),
                };
                // Die Werte muessen gelesen sein, bevor der Zaehler erneut gelesen wird.
                fence(Ordering::Acquire);
                if s.seq.load(Ordering::Relaxed) == before {
                    return reading;
                }
            }
            tries = tries.wrapping_add(1);
            if tries.is_multiple_of(64) {
                std::thread::yield_now();
            } else {
                std::hint::spin_loop();
            }
        }
    }

    /// Wunsch an den Messthread, integrierte Lautheit und True Peak zurueckzusetzen. Er wird
    /// bei der naechsten Leerung ausgefuehrt.
    pub fn request_reset(&self) {
        self.shared.resets.fetch_add(1, Ordering::Release);
    }

    /// Anzahl der Rueckstellwuensche seit dem Anlegen.
    pub fn resets(&self) -> u64 {
        self.shared.resets.load(Ordering::Acquire)
    }
}

/// Die Messung selbst, ohne Thread, damit sie sich Schritt fuer Schritt testen laesst.
#[derive(Debug)]
pub struct LoudnessCore {
    shared: Arc<Shared>,
    tap: Option<MasterTap>,
    meter: Option<LiveLoudness>,
    buf: Vec<f32>,
    seen_resets: u64,
    /// Verworfene Frames des Abgriffs beim Anhaengen, gemeldet wird nur, was danach dazukam.
    dropped_base: u64,
}

impl LoudnessCore {
    /// Eine Messung, die ihre Werte in `reader` veroeffentlicht. Je Leser darf es nur eine
    /// geben (einziger Schreiber des Seqlocks), deshalb nur innerhalb der app.
    pub(crate) fn new(reader: &LoudnessReader) -> Self {
        Self {
            seen_resets: reader.resets(),
            shared: Arc::clone(&reader.shared),
            tap: None,
            meter: None,
            buf: vec![0.0; 2 * READ_FRAMES],
            dropped_base: 0,
        }
    }

    /// Misst ab jetzt den Abgriff einer neuen Engine, mit deren Rate und von vorn. Der alte
    /// Abgriff wird verworfen, seine Engine schreibt danach nichts mehr hinein. Offene
    /// Rueckstellwuensche sind damit erledigt.
    ///
    /// Was schon im Ring liegt, ist alt (er laeuft voll, solange niemand misst) und wird
    /// verworfen. Verworfene Frames zaehlen erst ab jetzt.
    pub fn attach(&mut self, mut tap: MasterTap) {
        while tap.read(&mut self.buf) == READ_FRAMES {}
        self.dropped_base = tap.dropped_frames();
        // `as` saettigt, die Rate der Engine ist immer endlich und positiv.
        self.meter = LiveLoudness::new(tap.sample_rate().round() as u32);
        self.seen_resets = self.shared.resets.load(Ordering::Acquire);
        self.publish(LoudnessReading::NONE);
        self.tap = Some(tap);
    }

    /// Fuehrt einen offenen Rueckstellwunsch aus, leert den Ring in die Messung und
    /// veroeffentlicht die Werte. Liefert die Anzahl der gemessenen Frames.
    pub fn step(&mut self) -> usize {
        let resets = self.shared.resets.load(Ordering::Acquire);
        let reset = resets != self.seen_resets;
        self.seen_resets = resets;
        let (Some(tap), Some(meter)) = (&mut self.tap, &mut self.meter) else {
            return 0;
        };
        if reset {
            meter.reset();
        }
        let mut fed = 0;
        loop {
            let n = tap.read(&mut self.buf);
            if let Some(frames) = self.buf.get(..2 * n) {
                meter.add_interleaved(frames);
            }
            fed += n;
            // Ein kurzes Lesen heisst, der Ring ist leer. So endet die Schleife auch dann,
            // wenn die Engine schneller schreibt, als gemessen wird.
            if n < READ_FRAMES {
                break;
            }
        }
        if fed > 0 || reset {
            let dropped = tap.dropped_frames().saturating_sub(self.dropped_base);
            let reading = reading_of(meter.reading(), dropped);
            self.publish(reading);
        }
        fed
    }

    /// Schreibt einen Satz Werte fuer die Leser. Es gibt genau einen Schreiber, diese Messung,
    /// deshalb reicht Laden und Speichern des Zaehlers.
    fn publish(&self, reading: LoudnessReading) {
        let s = &*self.shared;
        let seq = s.seq.load(Ordering::Relaxed);
        s.seq.store(seq.wrapping_add(1), Ordering::Relaxed);
        // Der ungerade Zaehler muss sichtbar sein, bevor sich die Werte aendern.
        fence(Ordering::Release);
        let [i, st, m, tp] = &s.values;
        i.store(reading.integrated_lufs.to_bits(), Ordering::Relaxed);
        st.store(reading.short_term_lufs.to_bits(), Ordering::Relaxed);
        m.store(reading.momentary_lufs.to_bits(), Ordering::Relaxed);
        tp.store(reading.true_peak_dbtp.to_bits(), Ordering::Relaxed);
        s.dropped.store(reading.dropped_frames, Ordering::Relaxed);
        s.seq.store(seq.wrapping_add(2), Ordering::Release);
    }
}

/// Der Messthread. Mit dem Drop endet er (Drop wartet auf ihn, hoechstens eine Leerung).
#[derive(Debug)]
pub struct LoudnessWorker {
    tx: Option<std::sync::mpsc::Sender<MasterTap>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl LoudnessWorker {
    /// Startet den Messthread, der in `reader` veroeffentlicht und `tap` misst, falls gegeben.
    pub fn spawn(reader: &LoudnessReader, tap: Option<MasterTap>) -> std::io::Result<Self> {
        use std::sync::mpsc::RecvTimeoutError;

        let (tx, rx) = std::sync::mpsc::channel::<MasterTap>();
        let mut core = LoudnessCore::new(reader);
        if let Some(tap) = tap {
            core.attach(tap);
        }
        let thread = std::thread::Builder::new()
            .name("arpeo-loudness".into())
            .spawn(move || {
                loop {
                    match rx.recv_timeout(DRAIN_INTERVAL) {
                        Ok(tap) => core.attach(tap),
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                    core.step();
                }
            })?;
        Ok(Self {
            tx: Some(tx),
            thread: Some(thread),
        })
    }

    /// Misst ab jetzt den Abgriff einer neuen Engine (siehe [`LoudnessCore::attach`]). Ist der
    /// Thread schon beendet, geht der Abgriff verloren.
    pub fn attach(&self, tap: MasterTap) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(tap);
        }
    }
}

impl Drop for LoudnessWorker {
    fn drop(&mut self) {
        self.tx = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn reading_of(live: LiveReading, dropped: u64) -> LoudnessReading {
    LoudnessReading {
        integrated_lufs: live.integrated_lufs,
        short_term_lufs: live.short_term_lufs,
        momentary_lufs: live.momentary_lufs,
        true_peak_dbtp: live.true_peak_dbtp,
        dropped_frames: dropped,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::{Command, Engine, TAP_FRAMES, demo_engine};

    const SR: f32 = 48_000.0;

    /// Demo Engine mit vollem Muster, spielend, samt ihrem Abgriff.
    fn busy_engine(sample_rate: f32) -> (Engine, MasterTap) {
        let (mut e, mut tx) = demo_engine(sample_rate);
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
        let tap = e.take_master_tap().unwrap();
        (e, tap)
    }

    /// Rendert `seconds` in Bloecken von 512 Frames und liefert den Ausgang.
    fn render(e: &mut Engine, sample_rate: f32, seconds: f32) -> Vec<f32> {
        let mut out = vec![0.0f32; 2 * (seconds * sample_rate) as usize];
        for block in out.chunks_mut(2 * 512) {
            e.render(block);
        }
        out
    }

    /// Wie `render`, aber die Messung leert den Ring alle 0,2 s, damit nichts ueberlaeuft.
    fn render_measured(
        e: &mut Engine,
        core: &mut LoudnessCore,
        sample_rate: f32,
        seconds: f32,
    ) -> Vec<f32> {
        let mut out = Vec::new();
        for _ in 0..(seconds / 0.2).round() as usize {
            out.extend(render(e, sample_rate, 0.2));
            core.step();
        }
        out
    }

    fn offline(out: &[f32], sample_rate: u32) -> rustdaw_analysis::Loudness {
        let (l, r): (Vec<f32>, Vec<f32>) =
            out.as_chunks::<2>().0.iter().map(|&[l, r]| (l, r)).unzip();
        rustdaw_analysis::loudness(&l, &r, sample_rate)
    }

    fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
        let until = std::time::Instant::now() + Duration::from_secs(10);
        while !ok() {
            assert!(std::time::Instant::now() < until, "Zeit abgelaufen: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_fresh_reader_has_no_measurement() {
        let r = LoudnessReader::new();
        assert_eq!(r.read(), LoudnessReading::NONE);
        assert!(r.read().is_unmeasured());
        assert_eq!(LoudnessReader::default().resets(), 0);
    }

    #[test]
    fn core_matches_the_offline_measure_of_the_engine_output() {
        let (mut e, tap) = busy_engine(SR);
        let reader = LoudnessReader::new();
        let mut core = LoudnessCore::new(&reader);
        core.attach(tap);
        let mut out = Vec::new();
        let mut fed = 0;
        for _ in 0..30 {
            out.extend(render(&mut e, SR, 0.2));
            fed += core.step();
        }
        assert_eq!(fed, out.len() / 2);
        let got = reader.read();
        let want = offline(&out, 48_000);
        assert!(want.integrated_lufs > -40.0, "der Lauf klingt: {want:?}");
        assert!(
            (got.integrated_lufs - want.integrated_lufs).abs() <= 0.1,
            "{got:?} {want:?}"
        );
        assert!((got.true_peak_dbtp - want.true_peak_dbtp).abs() <= 0.05);
        assert!(got.short_term_lufs.is_finite() && got.momentary_lufs.is_finite());
        assert_eq!(got.dropped_frames, 0);
        // Ein Leser kann die Werte auch ueber den Port lesen.
        assert_eq!(reader.clone().read(), got);
    }

    #[test]
    fn a_reset_request_restarts_the_measurement() {
        let (mut e, tap) = busy_engine(SR);
        let reader = LoudnessReader::new();
        let mut core = LoudnessCore::new(&reader);
        core.attach(tap);
        render_measured(&mut e, &mut core, SR, 3.0);
        assert!(reader.read().integrated_lufs.is_finite());
        reader.request_reset();
        assert_eq!(reader.resets(), 1);
        core.step();
        assert_eq!(reader.read(), LoudnessReading::NONE);
        // Danach zaehlt nur, was nach dem Wunsch kam.
        let after = render_measured(&mut e, &mut core, SR, 3.0);
        let want = offline(&after, 48_000);
        let got = reader.read();
        assert!(
            (got.integrated_lufs - want.integrated_lufs).abs() <= 0.1,
            "{got:?} {want:?}"
        );
        assert!((got.true_peak_dbtp - want.true_peak_dbtp).abs() <= 0.05);
        // Ein zweiter Wunsch.
        reader.request_reset();
        assert_eq!(reader.resets(), 2);
    }

    #[test]
    fn attaching_a_new_engine_starts_over_at_its_rate() {
        let (mut e, tap) = busy_engine(SR);
        let reader = LoudnessReader::new();
        let mut core = LoudnessCore::new(&reader);
        core.attach(tap);
        render(&mut e, SR, 2.0);
        core.step();
        assert!(reader.read().integrated_lufs.is_finite());

        let (mut fresh, tap) = busy_engine(96_000.0);
        core.attach(tap);
        assert_eq!(reader.read(), LoudnessReading::NONE);
        // Die alte Engine ist abgehaengt, nur die neue zaehlt.
        render(&mut e, SR, 1.0);
        let out = render_measured(&mut fresh, &mut core, 96_000.0, 3.0);
        let want = offline(&out, 96_000);
        let got = reader.read();
        assert!(
            (got.integrated_lufs - want.integrated_lufs).abs() <= 0.1,
            "{got:?} {want:?}"
        );
    }

    #[test]
    fn a_late_attach_discards_the_stale_backlog() {
        // Der Messthread startet erst, nachdem der Ring voll gelaufen ist: was davor lag, ist
        // alt und zaehlt weder als Messung noch als verworfen.
        let (mut e, tap) = busy_engine(SR);
        render(&mut e, SR, (TAP_FRAMES as f32 / SR) + 0.5);
        assert!(tap.dropped_frames() > 0);
        let reader = LoudnessReader::new();
        let mut core = LoudnessCore::new(&reader);
        core.attach(tap);
        assert_eq!(reader.read(), LoudnessReading::NONE);
        assert_eq!(core.step(), 0);
        assert_eq!(reader.read(), LoudnessReading::NONE);
        // Danach zaehlt nur das Neue, ohne die alten Verluste.
        let out = render_measured(&mut e, &mut core, SR, 3.0);
        let got = reader.read();
        let want = offline(&out, 48_000);
        assert!(
            (got.integrated_lufs - want.integrated_lufs).abs() <= 0.1,
            "{got:?} {want:?}"
        );
        assert_eq!(got.dropped_frames, 0);
    }

    #[test]
    fn an_overflowing_ring_is_reported() {
        let (mut e, tap) = busy_engine(SR);
        let reader = LoudnessReader::new();
        let mut core = LoudnessCore::new(&reader);
        core.attach(tap);
        let seconds = (TAP_FRAMES as f32 / SR) + 0.5;
        render(&mut e, SR, seconds);
        assert_eq!(core.step(), TAP_FRAMES);
        assert!(reader.read().dropped_frames > 0);
    }

    #[test]
    fn a_core_without_tap_publishes_nothing() {
        let reader = LoudnessReader::new();
        let mut core = LoudnessCore::new(&reader);
        assert_eq!(core.step(), 0);
        assert_eq!(reader.read(), LoudnessReading::NONE);
    }

    #[test]
    fn the_worker_measures_in_the_background_and_ends_on_drop() {
        let (mut e, tap) = busy_engine(SR);
        let reader = LoudnessReader::new();
        let worker = LoudnessWorker::spawn(&reader, Some(tap)).unwrap();
        render(&mut e, SR, 2.0);
        wait_for("erste Messung", || {
            reader.read().integrated_lufs.is_finite()
        });
        // Erst ausliefern lassen, was noch im Ring liegt, sonst misst der Thread es nach dem Reset.
        std::thread::sleep(DRAIN_INTERVAL * 3);
        reader.request_reset();
        wait_for("Zuruecksetzen", || reader.read().is_unmeasured());

        let (mut fresh, tap) = busy_engine(44_100.0);
        worker.attach(tap);
        render(&mut fresh, 44_100.0, 2.0);
        wait_for("neue Engine", || reader.read().integrated_lufs.is_finite());
        drop(worker);
        // Ohne Thread aendert sich nichts mehr.
        let last = reader.read();
        render(&mut fresh, 44_100.0, 1.0);
        std::thread::sleep(DRAIN_INTERVAL * 3);
        assert_eq!(reader.read(), last);
    }

    #[test]
    fn readers_never_see_a_torn_set_of_values() {
        // Der Schreiber legt immer Saetze mit gleichen Werten ab.
        let reader = LoudnessReader::new();
        let core = LoudnessCore::new(&reader);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let reads_done = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let seen = {
            let stop = Arc::clone(&stop);
            let reads_done = Arc::clone(&reads_done);
            let reader = reader.clone();
            std::thread::spawn(move || {
                let mut reads = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    let r = reader.read();
                    assert_eq!(r.integrated_lufs, r.short_term_lufs, "{r:?}");
                    assert_eq!(r.integrated_lufs, r.momentary_lufs, "{r:?}");
                    assert_eq!(r.integrated_lufs, r.true_peak_dbtp, "{r:?}");
                    reads += 1;
                    reads_done.store(reads, Ordering::Relaxed);
                }
                reads
            })
        };
        // Schreiber startet erst nach dem ersten Lesevorgang und laeuft, bis
        // genug Lesevorgaenge ueberlappt haben (hoechstens 2 s).
        const MIN_READS: u64 = 1_000;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while reads_done.load(Ordering::Relaxed) == 0 && std::time::Instant::now() < deadline {
            std::thread::yield_now();
        }
        let mut i = 0u32;
        while i < 200_000
            || (reads_done.load(Ordering::Relaxed) < MIN_READS
                && std::time::Instant::now() < deadline)
        {
            let v = -f64::from(i % 1000);
            i = i.wrapping_add(1);
            let live = LiveReading {
                integrated_lufs: v,
                short_term_lufs: v,
                momentary_lufs: v,
                true_peak_dbtp: v,
                ..LiveReading::NONE
            };
            core.publish(reading_of(live, 0));
        }
        stop.store(true, Ordering::Relaxed);
        assert!(seen.join().unwrap() >= MIN_READS);
    }
}
