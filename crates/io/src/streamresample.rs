//! Resampling im Lese Thread (ADR 0026, Nachtrag "Resampling im Strom"). Läuft nur auf dem Lese
//! Thread oder der Steuerseite, nie im Audio Thread.
//!
//! Gleicher Resampler und gleiche Einstellung wie im Speicher Lader (`resample` in `lib.rs`):
//! der FFT Resampler von `rubato`, Chunk 1 024, Stereo, feste Eingabe. Er rechnet in Einheiten
//! von `fft_size_in` Frames (bei 44,1 auf 48 kHz 294 auf 320). Eine Einheit hängt nur von ihrer
//! eigenen Eingabe und vom Überlapp der Einheit davor ab, der Überlapp wiederum nur von deren
//! Eingabe. Das macht Suchen exakt: der Strom beginnt eine Einheit vor der, die das Ziel
//! enthält, an einem Vielfachen von `fft_size_in` (Zustand zurückgesetzt, Eingabe davor Stille).
//! Die Ausgabe dieser Vorlauf Einheit ist falsch und wird verworfen, ab der nächsten ist sie
//! Sample für Sample dieselbe wie bei einem durchgehenden Lauf. Das Ende füllt Stille nach,
//! wie `process_all`.
//!
//! Länge und Verzögerung: `process_all` liefert `ceil(ratio * frames)` Frames und schneidet die
//! Filter Verzögerung (`fft_size_out / 2`) vorn ab. Der Strom macht dasselbe.

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

use crate::LoadError;
use crate::diskstream::Source;

/// Chunk Größe wie im Speicher Lader.
const CHUNK: usize = 1024;

fn err(e: &dyn std::fmt::Display) -> LoadError {
    LoadError::Resample(e.to_string())
}

fn make_fft(from: u32, to: u32) -> Result<Fft<f32>, LoadError> {
    if from == 0 || to == 0 {
        return Err(LoadError::InvalidRate);
    }
    Fft::<f32>::new(from as usize, to as usize, CHUNK, 2, FixedSync::Input).map_err(|e| err(&e))
}

/// Länge in Frames, die `load_audio` für eine Datei mit `frames` Frames bei der Rate `from`
/// nach der Wandlung auf `to` liefert (`ceil(ratio * frames)`, mit dem Verhältnis des
/// Resamplers selbst, damit auch die Rundung dieselbe ist).
pub fn resampled_frames(frames: u64, from: u32, to: u32) -> Result<u64, LoadError> {
    if from == to {
        return Ok(frames);
    }
    let fft = make_fft(from, to)?;
    Ok((fft.resample_ratio() * frames as f64).ceil() as u64)
}

pub(crate) struct Resampled {
    inner: Box<Source>,
    fft: Fft<f32>,
    rate: u32,
    in_frames: u64,
    out_frames: u64,
    unit_in: u64,
    unit_out: u64,
    delay: u64,
    /// Nächster auszugebender Frame (nach dem Abschneiden der Verzögerung).
    pos: u64,
    /// Nächster Frame der Quelle, der noch gelesen wird.
    in_pos: u64,
    /// Rohe Ausgabe Frames, die noch verworfen werden (Verzögerung, Vorlauf).
    skip: usize,
    /// Fertige Frames (verschränkt, Stereo) und der Anfang darin.
    ready: Vec<f32>,
    ready_at: usize,
    in_buf: Vec<f32>,
    out_buf: Vec<f32>,
    raw: Vec<f32>,
}

impl Resampled {
    pub(crate) fn new(inner: Source, to: u32) -> Result<Self, LoadError> {
        let from = inner.rate();
        let fft = make_fft(from, to)?;
        let in_frames = inner.frames();
        let out_frames = (fft.resample_ratio() * in_frames as f64).ceil() as u64;
        let mut this = Self {
            unit_in: fft.fft_size_in() as u64,
            unit_out: fft.fft_size_out() as u64,
            delay: fft.output_delay() as u64,
            inner: Box::new(inner),
            fft,
            rate: to,
            in_frames,
            out_frames,
            pos: 0,
            in_pos: 0,
            skip: 0,
            ready: Vec::new(),
            ready_at: 0,
            in_buf: Vec::new(),
            out_buf: Vec::new(),
            raw: Vec::new(),
        };
        this.seek(0)?;
        Ok(this)
    }

    /// Zielrate.
    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    /// Länge in Frames der Zielrate.
    pub(crate) fn frames(&self) -> u64 {
        self.out_frames
    }

    /// Springt auf Ausgabe Frame `frame` (höchstens bis zum Ende).
    pub(crate) fn seek(&mut self, frame: u64) -> Result<(), LoadError> {
        let frame = frame.min(self.out_frames);
        self.pos = frame;
        self.ready.clear();
        self.ready_at = 0;
        self.fft.reset();
        // Rohe Ausgabe Position, Einheit dort, eine Einheit Vorlauf davor.
        let raw_at = frame + self.delay;
        let start = (raw_at / self.unit_out).saturating_sub(1);
        self.skip = (raw_at - start * self.unit_out) as usize;
        self.in_pos = (start * self.unit_in).min(self.in_frames);
        if frame < self.out_frames && self.in_pos < self.in_frames {
            self.inner.seek(self.in_pos)?;
        }
        Ok(())
    }

    /// Hängt bis zu `frames` Frames (verschränkt, Stereo) an `out` und liefert ihre Zahl.
    pub(crate) fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<usize, LoadError> {
        let want = frames.min(usize::try_from(self.out_frames - self.pos).unwrap_or(usize::MAX));
        let mut got = 0;
        while got < want {
            if self.ready_at >= self.ready.len() {
                self.refill()?;
                continue;
            }
            let n = ((self.ready.len() - self.ready_at) / 2).min(want - got);
            out.extend_from_slice(&self.ready[self.ready_at..self.ready_at + n * 2]);
            self.ready_at += n * 2;
            got += n;
        }
        self.pos += got as u64;
        Ok(got)
    }

    /// Rechnet einen Chunk (Stille hinter dem Ende der Quelle) nach `ready`, ohne die Frames,
    /// die noch zu verwerfen sind.
    fn refill(&mut self) -> Result<(), LoadError> {
        let n_in = self.fft.input_frames_next();
        self.in_buf.clear();
        self.in_buf.resize(n_in * 2, 0.0);
        let avail =
            usize::try_from(self.in_frames - self.in_pos).map_or(n_in, |left| left.min(n_in));
        if avail > 0 {
            self.inner.read(avail, &mut self.raw)?;
            let ch = self.inner.channels();
            let got = self.raw.len() / ch;
            let (l, r) = crate::to_stereo(&self.raw[..got * ch], ch);
            for (i, (l, r)) in l.iter().zip(&r).enumerate() {
                self.in_buf[i * 2] = *l;
                self.in_buf[i * 2 + 1] = *r;
            }
            self.in_pos += got as u64;
            if got < avail {
                // Die Quelle endet früher als der Kopf behauptet: ab hier Stille.
                self.in_frames = self.in_pos;
            }
        }
        let max = self.fft.output_frames_max();
        self.out_buf.clear();
        self.out_buf.resize(max * 2, 0.0);
        let input = InterleavedSlice::new(&self.in_buf, 2, n_in).map_err(|e| err(&e))?;
        let mut output =
            InterleavedSlice::new_mut(&mut self.out_buf, 2, max).map_err(|e| err(&e))?;
        let (_, n_out) = self
            .fft
            .process_into_buffer(&input, &mut output, None)
            .map_err(|e| err(&e))?;
        let drop = self.skip.min(n_out);
        self.skip -= drop;
        self.ready.clear();
        self.ready
            .extend_from_slice(&self.out_buf[drop * 2..n_out * 2]);
        self.ready_at = 0;
        Ok(())
    }
}
