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
//!   das sind hoechstens [`DRAIN_INTERVAL`] Audio.
//! * **Entwurf fuer die Oberflaeche.** [`MasterLoudnessPort`] ist der Port, ueber den der
//!   Master Kanal im Vollbild Mixer die Werte lesen soll. Er ist noch nicht verdrahtet (siehe
//!   ADR 0004, Nachtrag Master Lautheit).

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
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
    /// Frames, die die Engine verworfen hat, weil der Ring voll war (seit Start der Engine).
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

/// Entwurf: Port der Oberflaeche fuer LUFS und True Peak im Master Kanal des Mixers.
///
/// TODO(ui): Der Mixer (`crates/ui/src/mixer`) kennt diesen Port noch nicht. Verdrahten
/// entweder als eigener UI Port wie `AudioDevices` (Trait in `ui`, Umsetzung hier) oder ueber
/// ein neues Protokoll Ereignis (Aenderung an `protocol`, braucht beide Personen). Siehe ADR
/// 0004, Nachtrag Master Lautheit.
pub trait MasterLoudnessPort {
    /// Die aktuellen Werte, blockiert nie.
    fn master_loudness(&self) -> LoudnessReading;

    /// Setzt integrierte Lautheit und True Peak zurueck, etwa per Klick auf die Anzeige.
    fn reset_master_loudness(&self);
}

/// Die geteilten Werte: ein Seqlock ueber die Messwerte und der Zaehler der Rueckstellwuensche.
#[derive(Debug, Default)]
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

    /// Die zuletzt veroeffentlichten Werte.
    pub fn read(&self) -> LoudnessReading {
        LoudnessReading::NONE
    }

    /// Wunsch an den Messthread, integrierte Lautheit und True Peak zurueckzusetzen.
    pub fn request_reset(&self) {}

    /// Anzahl der Rueckstellwuensche seit dem Anlegen.
    pub fn resets(&self) -> u64 {
        0
    }
}

impl MasterLoudnessPort for LoudnessReader {
    fn master_loudness(&self) -> LoudnessReading {
        self.read()
    }

    fn reset_master_loudness(&self) {
        self.request_reset();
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
}

impl LoudnessCore {
    /// Eine Messung, die ihre Werte in `reader` veroeffentlicht.
    pub fn new(reader: &LoudnessReader) -> Self {
        Self {
            shared: Arc::clone(&reader.shared),
            tap: None,
            meter: None,
            buf: vec![0.0; 2 * READ_FRAMES],
            seen_resets: 0,
        }
    }

    /// Misst ab jetzt den Abgriff einer neuen Engine, mit deren Rate und von vorn.
    pub fn attach(&mut self, tap: MasterTap) {
        self.tap = Some(tap);
    }

    /// Fuehrt einen offenen Rueckstellwunsch aus, leert den Ring in die Messung und
    /// veroeffentlicht die Werte. Liefert die Anzahl der gemessenen Frames.
    pub fn step(&mut self) -> usize {
        let _ = (&mut self.meter, &mut self.buf, self.seen_resets);
        0
    }

    /// Schreibt einen Satz Werte fuer die Leser (einziger Schreiber).
    fn publish(&self, reading: LoudnessReading) {
        let _ = (&self.shared, reading);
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
        let _ = (reader, tap);
        Ok(Self {
            tx: None,
            thread: None,
        })
    }

    /// Misst ab jetzt den Abgriff einer neuen Engine (siehe [`LoudnessCore::attach`]).
    pub fn attach(&self, tap: MasterTap) {
        let _ = tap;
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
        assert_eq!(r.master_loudness(), LoudnessReading::NONE);
        assert_eq!(LoudnessReader::default().resets(), 0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
        assert_eq!(reader.clone().master_loudness(), got);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
        // Ein zweiter Wunsch durch den Port.
        reader.reset_master_loudness();
        assert_eq!(reader.resets(), 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn the_worker_measures_in_the_background_and_ends_on_drop() {
        let (mut e, tap) = busy_engine(SR);
        let reader = LoudnessReader::new();
        let worker = LoudnessWorker::spawn(&reader, Some(tap)).unwrap();
        render(&mut e, SR, 2.0);
        wait_for("erste Messung", || {
            reader.read().integrated_lufs.is_finite()
        });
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
    #[ignore = "implemented in next commit"]
    fn readers_never_see_a_torn_set_of_values() {
        // Der Schreiber legt immer Saetze mit gleichen Werten ab.
        let reader = LoudnessReader::new();
        let core = LoudnessCore::new(&reader);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = {
            let stop = Arc::clone(&stop);
            let reader = reader.clone();
            std::thread::spawn(move || {
                let mut reads = 0u64;
                while !stop.load(Ordering::Relaxed) {
                    let r = reader.read();
                    assert_eq!(r.integrated_lufs, r.short_term_lufs, "{r:?}");
                    assert_eq!(r.integrated_lufs, r.momentary_lufs, "{r:?}");
                    assert_eq!(r.integrated_lufs, r.true_peak_dbtp, "{r:?}");
                    reads += 1;
                }
                reads
            })
        };
        for i in 0..200_000u32 {
            let v = -f64::from(i % 1000);
            let live = LiveReading {
                integrated_lufs: v,
                short_term_lufs: v,
                momentary_lufs: v,
                true_peak_dbtp: v,
            };
            core.publish(reading_of(live, 0));
        }
        stop.store(true, Ordering::Relaxed);
        assert!(seen.join().unwrap() > 0);
    }
}
