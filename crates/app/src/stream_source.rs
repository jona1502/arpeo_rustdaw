//! Gestreamte Quellen für den Plan (ADR 0026, Nachtrag "Einbindung in den Plan"; Nachtrag
//! "Pool und aufgeschobenes Öffnen").
//!
//! Lange Dateien (WAV, FLAC, MP3, OGG) in der Engine Rate werden nicht ganz dekodiert. Statt dessen
//! legt die app je Bereich einen aufgeschobenen [`DiskStream`] an (Ring und ein Eintrag im Pool der
//! Lese Threads, keine Datei, kein Thread) und reicht den [`StreamReader`] als [`FrameSource`] in
//! `ClipAudio::streamed`. Gelesen wird erst, wenn die Engine den Strom beim Plan Tausch auf seinen
//! Offset stellt (`StreamCell::start`). Hat der alte Plan denselben Strom (gleiche Datei, gleicher
//! Offset, `StreamKey`), übernimmt der neue Plan den laufenden und der frische bleibt leer. Der
//! `DiskStream` gehört dem `ClipAudio` (als `keep_alive`) und wird freigegeben, wenn der Plan über
//! den Rückgabe Ring zur Steuerseite kommt und dort fällt, nie im Audio Thread.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use rustdaw_engine::{ClipAudio, FrameSource, StreamCell, StreamKey};
use rustdaw_io::{DiskStream, StreamReader};

/// Ring Länge je Strom in Sekunden.
pub const PREFETCH_SECONDS: f32 = 2.0;

/// Eine Datei, die gestreamt wird: Pfad, Länge in Frames der Engine Rate und diese Rate. Hat die
/// Datei eine andere Rate, wandelt der Lese Thread des Stroms (ADR 0026, Nachtrag "Resampling im
/// Strom").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub path: std::path::PathBuf,
    pub frames: u64,
    pub rate: u32,
}

/// Adapter vom `StreamReader` der io auf die Schnittstelle der Engine.
struct ReaderSource(StreamReader);

impl FrameSource for ReaderSource {
    fn position(&mut self) -> u64 {
        self.0.position()
    }

    fn ready(&mut self) -> bool {
        self.0.poll()
    }

    fn seek(&mut self, frame: u64) {
        self.0.seek(frame);
    }

    fn read(&mut self, out: &mut [f32]) -> usize {
        self.0.read(out)
    }
}

/// Wie ein `DiskStream` als `keep_alive` mitreist: nur Atomics und der Pool Eintrag, nichts wird
/// je über eine Referenz geteilt. Beim Fallen meldet er den Auftrag nur ab, ohne zu warten.
#[allow(dead_code)]
struct KeepAlive(DiskStream);

/// Legt einen Strom für einen Bereich an, der bei Frame `offset` der Quelle beginnt. Die Datei
/// wird erst geöffnet und gelesen, wenn die Engine den Strom startet (siehe oben): das Anlegen
/// kostet Mikrosekunden und keinen Speicher, auch für hunderte Bereiche in jedem Plan. Liefert das
/// Audio für den Bereich und den Strom für `Plan::streams`. `None`, wenn es die Datei nicht (mehr)
/// gibt oder kein Lese Thread läuft: der Bereich spielt dann Stille.
pub fn open_region(info: &StreamInfo, offset: u64) -> Option<(Arc<ClipAudio>, StreamCell)> {
    if !std::fs::metadata(&info.path).is_ok_and(|m| m.is_file()) {
        return None;
    }
    let (stream, reader) =
        DiskStream::open_deferred(&info.path, PREFETCH_SECONDS, info.rate, info.frames).ok()?;
    let frames = usize::try_from(info.frames).ok()?;
    let audio = Arc::new(ClipAudio::streamed(frames));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    info.path.hash(&mut hasher);
    let key = StreamKey {
        file: hasher.finish(),
        offset,
    };
    let cell = StreamCell::new(
        &audio,
        key,
        Box::new(ReaderSource(reader)),
        Box::new(KeepAlive(stream)),
    )?;
    Some((audio, cell))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip_loader::{ClipLoader, LoadState, Source};
    use crate::plan_build::build_plan;
    use crate::plan_build::tests::{add_clip, project};
    use rustdaw_engine::{Command, demo_engine};
    use rustdaw_io::{AudioBuffer, WavFormat, write_wav};
    use rustdaw_model::AssetId;
    use std::path::PathBuf;
    use std::time::Duration;

    const SR: u32 = 48_000;
    const FRAMES: usize = 4 * SR as usize;

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("arpeo-streamsrc-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_fixture(dir: &std::path::Path, name: &str, rate: u32, frames: usize) -> PathBuf {
        let left: Vec<f32> = (0..frames)
            .map(|i| 0.4 * ((i % 200) as f32 / 200.0 - 0.5))
            .collect();
        let right = left.iter().map(|v| v * -0.5).collect();
        let path = dir.join(name);
        let buf = AudioBuffer {
            sample_rate: rate,
            left,
            right,
        };
        write_wav(&path, &buf, WavFormat::Float32).unwrap();
        path
    }

    fn loaded(path: &std::path::Path, threshold: f64) -> ClipLoader {
        let mut l = ClipLoader::new(SR, 1).unwrap();
        l.set_stream_threshold(threshold);
        l.request(AssetId(1), path);
        l.wait_idle(Duration::from_secs(20));
        l
    }

    #[test]
    fn loader_streams_only_long_wav_above_the_threshold() {
        let dir = temp_dir("threshold");
        let long = write_fixture(&dir, "long.wav", SR, FRAMES);
        let l = loaded(&long, 1.0);
        let Some(LoadState::Streamed(info)) = l.state(AssetId(1)) else {
            panic!("expected a stream, got {:?}", l.state(AssetId(1)));
        };
        assert_eq!(info.frames, FRAMES as u64);
        assert!(l.buffer(AssetId(1)).is_none());
        assert_eq!(l.total_bytes(), 0);
        // Unter der Schwelle bleibt es im Speicher.
        assert!(matches!(
            loaded(&long, 10.0).state(AssetId(1)),
            Some(LoadState::Ready(_))
        ));
        // Andere Rate: gestreamt und im Lese Thread gewandelt, Länge wie im Speicher.
        let other = write_fixture(&dir, "other.wav", 44_100, FRAMES);
        let l = loaded(&other, 1.0);
        let Some(LoadState::Streamed(info)) = l.state(AssetId(1)) else {
            panic!("expected a stream for a 44.1 kHz file");
        };
        let mem = rustdaw_io::load_audio(&other, SR).unwrap();
        assert_eq!(info.frames, mem.left.len() as u64);
        // Die Schwelle zählt in Sekunden der Engine Rate: darunter bleibt es im Speicher.
        assert!(matches!(
            loaded(&other, 10.0).state(AssetId(1)),
            Some(LoadState::Ready(_))
        ));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn streamed_plan_renders_bit_identical_to_the_memory_plan() {
        let dir = temp_dir("identical");
        let path = write_fixture(&dir, "long.wav", SR, FRAMES);
        let mut p = project(120.0);
        // Eine Sekunde Clip mit Offset (480 Ticks, 12 000 Frames).
        add_clip(&mut p, 0, 1, (0, 1920, 480), 0.0);
        let render = |threshold: f64| {
            let l = loaded(&path, threshold);
            let plan = build_plan(1, SR, &p, &[], |a| l.source(a));
            assert_eq!(plan.regions.len(), 1);
            assert_eq!(plan.regions[0].audio.is_streamed(), threshold < 10.0);
            let (mut e, mut tx) = demo_engine(SR as f32);
            tx.send(Command::SetMaster(1.0)).unwrap();
            tx.set_plan(Box::new(plan)).unwrap();
            e.render(&mut [0.0; 2]);
            // Der Lese Thread quittiert die Suche auf den Offset und füllt den Ring.
            std::thread::sleep(Duration::from_millis(300));
            tx.send(Command::Play).unwrap();
            let mut out = vec![0.0f32; 2 * 50_000];
            for b in out.chunks_mut(2 * 256) {
                e.render(b);
            }
            out
        };
        let mem = render(100.0);
        let streamed = render(1.0);
        assert!(mem.iter().map(|v| v.abs()).sum::<f32>() > 100.0);
        // Bis zum Songende (48 000 Frames), danach springt die Wiedergabe an den Anfang und der
        // Strom braucht seine Suche.
        let end = 2 * 47_900;
        let first = mem[..end]
            .iter()
            .zip(&streamed[..end])
            .position(|(a, b)| a != b);
        assert_eq!(first, None, "first difference (sample index)");
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn loop_wrap_in_a_streamed_clip_plays_at_once_from_the_head() {
        let dir = temp_dir("loophead");
        let path = write_fixture(&dir, "long.wav", SR, FRAMES);
        let mut p = project(120.0);
        // Zwei Sekunden Clip, Schleife von 0,5 s bis 1 s (Wechsel bei Frame 48 000).
        add_clip(&mut p, 0, 1, (0, 3840, 0), 0.0);
        p.loop_range = Some((rustdaw_model::Tick(960), rustdaw_model::Tick(1920)));
        let render = |threshold: f64| {
            let l = loaded(&path, threshold);
            let plan = build_plan(1, SR, &p, &[], |a| l.source(a));
            let (mut e, mut tx) = demo_engine(SR as f32);
            tx.send(Command::SetMaster(1.0)).unwrap();
            tx.set_plan(Box::new(plan)).unwrap();
            tx.send(Command::SetLoop { on: true }).unwrap();
            e.render(&mut [0.0; 2]);
            std::thread::sleep(Duration::from_millis(300));
            tx.send(Command::Play).unwrap();
            let mut out = vec![0.0f32; 2 * 110_000];
            for b in out.chunks_mut(2 * 256) {
                e.render(b);
            }
            out
        };
        let mem = render(100.0);
        let streamed = render(1.0);
        assert!(mem.iter().map(|v| v.abs()).sum::<f32>() > 100.0);
        // Nach der Überblendung klingt der Schleifenanfang aus dem Kopf, ohne die rund 100 ms
        // Stille einer Suche, bis zum Ende des Kopfes (12 000 Frames).
        for wrap in [48_000usize, 72_000] {
            let (from, to) = (2 * (wrap + 300), 2 * (wrap + 11_000));
            assert!(streamed[from..to].iter().map(|v| v.abs()).sum::<f32>() > 50.0);
            assert_eq!(mem[from..to], streamed[from..to], "Wechsel bei {wrap}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    /// Fixtures der io: vier Sekunden Stereo bei 44,1 kHz.
    fn io_fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../io/tests/fixtures")
            .join(name)
    }

    #[test]
    fn loader_streams_long_flac_mp3_and_ogg_also_in_another_rate() {
        for name in ["s.flac", "s.mp3", "s.ogg"] {
            let path = io_fixture(name);
            let mut l = ClipLoader::new(44_100, 1).unwrap();
            l.set_stream_threshold(1.0);
            l.request(AssetId(1), &path);
            l.wait_idle(Duration::from_secs(20));
            let Some(LoadState::Streamed(info)) = l.state(AssetId(1)) else {
                panic!("{name}: expected a stream, got {:?}", l.state(AssetId(1)));
            };
            let mem = rustdaw_io::load_audio(&path, 44_100).unwrap();
            assert_eq!(info.frames, mem.left.len() as u64, "{name}");
            // Unter der Schwelle bleibt es im Speicher.
            l.set_stream_threshold(10.0);
            l.request(AssetId(2), &path);
            l.wait_idle(Duration::from_secs(20));
            assert!(
                matches!(l.state(AssetId(2)), Some(LoadState::Ready(_))),
                "{name}"
            );
            // Andere Rate: gestreamt, Länge in Frames der Engine Rate wie im Speicher.
            let mut other = ClipLoader::new(48_000, 1).unwrap();
            other.set_stream_threshold(1.0);
            other.request(AssetId(1), &path);
            other.wait_idle(Duration::from_secs(20));
            let Some(LoadState::Streamed(info)) = other.state(AssetId(1)) else {
                panic!(
                    "{name}: expected a stream, got {:?}",
                    other.state(AssetId(1))
                );
            };
            let mem = rustdaw_io::load_audio(&path, 48_000).unwrap();
            assert_eq!(info.frames, mem.left.len() as u64, "{name} @ 48 kHz");
        }
    }

    #[test]
    fn streamed_flac_mp3_ogg_plans_render_identical_to_the_memory_plan() {
        const RATE: u32 = 44_100;
        for name in ["s.flac", "s.mp3", "s.ogg"] {
            let path = io_fixture(name);
            let mut p = project(120.0);
            add_clip(&mut p, 0, 1, (0, 1920, 480), 0.0);
            let render = |threshold: f64| {
                let mut l = ClipLoader::new(RATE, 1).unwrap();
                l.set_stream_threshold(threshold);
                l.request(AssetId(1), &path);
                l.wait_idle(Duration::from_secs(20));
                let plan = build_plan(1, RATE, &p, &[], |a| l.source(a));
                assert_eq!(plan.regions.len(), 1, "{name}");
                assert_eq!(plan.regions[0].audio.is_streamed(), threshold < 10.0);
                let (mut e, mut tx) = demo_engine(RATE as f32);
                tx.send(Command::SetMaster(1.0)).unwrap();
                tx.set_plan(Box::new(plan)).unwrap();
                e.render(&mut [0.0; 2]);
                std::thread::sleep(Duration::from_millis(300));
                tx.send(Command::Play).unwrap();
                let mut out = vec![0.0f32; 2 * 40_000];
                for b in out.chunks_mut(2 * 256) {
                    e.render(b);
                }
                out
            };
            let mem = render(100.0);
            let streamed = render(1.0);
            assert!(mem.iter().map(|v| v.abs()).sum::<f32>() > 100.0, "{name}");
            let first = mem.iter().zip(&streamed).position(|(a, b)| a != b);
            assert_eq!(first, None, "{name}: first difference (sample index)");
        }
    }

    #[test]
    fn streamed_plans_in_another_rate_render_identical_to_the_memory_plan() {
        const RATE: u32 = 48_000;
        let dir = temp_dir("otherrate");
        let wav = write_fixture(&dir, "long44.wav", 44_100, 4 * 44_100);
        for path in [io_fixture("s.flac"), io_fixture("s.ogg"), wav] {
            let mut p = project(120.0);
            // Clip mit Offset und Schleife über dem Wechsel (Kopf aus `read_span`).
            add_clip(&mut p, 0, 1, (0, 3840, 480), 0.0);
            p.loop_range = Some((rustdaw_model::Tick(960), rustdaw_model::Tick(1920)));
            let render = |threshold: f64| {
                let mut l = ClipLoader::new(RATE, 1).unwrap();
                l.set_stream_threshold(threshold);
                l.request(AssetId(1), &path);
                l.wait_idle(Duration::from_secs(20));
                let plan = build_plan(1, RATE, &p, &[], |a| l.source(a));
                assert_eq!(plan.regions.len(), 1);
                assert_eq!(plan.regions[0].audio.is_streamed(), threshold < 10.0);
                let (mut e, mut tx) = demo_engine(RATE as f32);
                tx.send(Command::SetMaster(1.0)).unwrap();
                tx.set_plan(Box::new(plan)).unwrap();
                tx.send(Command::SetLoop { on: true }).unwrap();
                e.render(&mut [0.0; 2]);
                std::thread::sleep(Duration::from_millis(300));
                tx.send(Command::Play).unwrap();
                let mut out = vec![0.0f32; 2 * 110_000];
                for b in out.chunks_mut(2 * 256) {
                    e.render(b);
                }
                out
            };
            let mem = render(100.0);
            let streamed = render(1.0);
            assert!(mem.iter().map(|v| v.abs()).sum::<f32>() > 100.0);
            // Bis zum ersten Wechsel (Frame 48 000) gleich, nach der Überblendung auch der
            // Schleifenanfang aus dem Kopf.
            assert_eq!(mem[..2 * 47_900], streamed[..2 * 47_900], "{path:?}");
            let (from, to) = (2 * (48_000 + 300), 2 * (48_000 + 11_000));
            assert_eq!(mem[from..to], streamed[from..to], "{path:?}: Schleifenkopf");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn source_open_shares_buffers_and_opens_streams_per_region() {
        let dir = temp_dir("open");
        let path = write_fixture(&dir, "long.wav", SR, FRAMES);
        let l = loaded(&path, 10.0);
        let Some(Source::Memory(a)) = l.source(AssetId(1)) else {
            panic!("expected memory");
        };
        let s = Source::Memory(Arc::clone(&a));
        assert!(Arc::ptr_eq(&s.open(5).unwrap().0, &a));
        let st = Source::Stream(StreamInfo {
            path: path.clone(),
            frames: FRAMES as u64,
            rate: SR,
        });
        let ((x, cx), (y, cy)) = (st.open(0).unwrap(), st.open(0).unwrap());
        assert!(cx.is_some() && cy.is_some());
        assert!(!Arc::ptr_eq(&x, &y), "each region gets its own stream");
        assert!(x.is_streamed() && x.len() == FRAMES);
        let gone = Source::Stream(StreamInfo {
            path: dir.join("missing.wav"),
            frames: 10,
            rate: SR,
        });
        assert!(gone.open(0).is_none());
        std::fs::remove_dir_all(dir).ok();
    }
}
