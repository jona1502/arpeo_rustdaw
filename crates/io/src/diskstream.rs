//! Streaming von langen Dateien: ein Hintergrund Thread dekodiert voraus in einen Ringpuffer.

use std::path::Path;

use crate::LoadError;

/// Steuerseite eines Datenstroms. Beim Verwerfen endet der Lese Thread.
pub struct DiskStream;

/// Audio Thread Seite: holt nur fertige Frames aus dem Ring.
pub struct StreamReader;

impl DiskStream {
    pub fn open(
        _path: impl AsRef<Path>,
        _prefetch_secs: f32,
    ) -> Result<(Self, StreamReader), LoadError> {
        unimplemented!()
    }
    pub fn seek(&self, _frame: u64) {
        unimplemented!()
    }
    pub fn set_paused(&self, _paused: bool) {
        unimplemented!()
    }
    pub fn sample_rate(&self) -> u32 {
        unimplemented!()
    }
    pub fn frames(&self) -> u64 {
        unimplemented!()
    }
}

impl StreamReader {
    pub fn read(&mut self, _out: &mut [f32]) -> usize {
        unimplemented!()
    }
    pub fn underruns(&self) -> u64 {
        unimplemented!()
    }
    pub fn position(&self) -> u64 {
        unimplemented!()
    }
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
            "rustdaw-diskstream-{}-{}.wav",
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
        s.set_paused(false);
        assert_eq!(read_frames(&mut r, 10).len(), 20);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn drop_joins_the_thread() {
        let path = temp_wav(30_000, 2);
        let (s, r) = DiskStream::open(&path, 0.1).unwrap();
        let t = Instant::now();
        drop(s);
        assert!(t.elapsed() < Duration::from_secs(2));
        drop(r);
        std::fs::remove_file(path).ok();
    }

    #[test]
    fn rejects_non_wav() {
        assert!(DiskStream::open("/nonexistent/file.wav", 1.0).is_err());
    }
}
