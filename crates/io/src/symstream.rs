//! Strömendes Dekodieren und Suchen für FLAC, MP3 und OGG über `symphonia` (ADR 0026, Nachtrag
//! "Weitere Formate"). Läuft nur auf dem Lese Thread oder der Steuerseite, nie im Audio Thread.
//!
//! Positionen zählen in Frames der Datei nach dem Abschneiden von Verzögerung und Auffüllung des
//! Encoders (der Dekoder arbeitet gapless, wie bei `load_audio`), Frame 0 ist also derselbe wie im
//! Speicher Lader. Suchen: `symphonia` springt genau (`SeekMode::Accurate`) auf ein Paket vor
//! dem Ziel, der Dekoder wird zurückgesetzt, dann wird bis zum Zielframe dekodiert und verworfen.

use std::path::Path;

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions, well_known};
use symphonia::core::errors::Error;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::Timestamp;

use crate::{LoadError, map_symphonia};

/// Frames, die vor dem Ziel dekodiert und verworfen werden. MP3 (Überlappung der Filterbank und
/// Bit Reservoir) und Vorbis (Überlappung der Blöcke) brauchen Vorlauf, sonst klingt der Anfang
/// nach einer Suche anders als im Speicher Lader.
const PREROLL: u64 = 4 * 1152;

pub(crate) struct SymReader {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    rate: u32,
    channels: usize,
    frames: u64,
    /// Frame, den der nächste gelieferte Sample hat.
    pos: u64,
    /// Nach einer Suche gilt die Zeit des nächsten Pakets mit Daten als Position.
    anchor: Option<u64>,
    /// Dekodierte, noch nicht gelieferte Samples (verschränkt) und der Anfang darin.
    pending: Vec<f32>,
    pending_at: usize,
    scratch: Vec<f32>,
    ended: bool,
}

impl SymReader {
    /// Öffnet die Datei und liest Rate, Kanäle und Länge aus dem Kopf. Ohne bekannte Länge
    /// (MP3 ohne Xing Kopf und ohne Schätzung) ist `Unsupported`: dann streamt nichts.
    pub(crate) fn open(path: &Path) -> Result<Self, LoadError> {
        let file = std::fs::File::open(path).map_err(LoadError::Io)?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                stream,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(map_symphonia)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or(LoadError::Unsupported)?;
        let track_id = track.id;
        let frames = track.num_frames.ok_or(LoadError::Unsupported)?;
        let delay_known = track.delay.is_some();
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or(LoadError::Unsupported)?;
        // Eine MP3 Länge ohne LAME Kopf ist aus der Bitrate geschätzt und weicht vom Lader ab.
        if params.codec == well_known::CODEC_ID_MP3 && !delay_known {
            return Err(LoadError::Unsupported);
        }
        let rate = params.sample_rate.unwrap_or(0);
        let channels = params.channels.as_ref().map_or(0, |c| c.count());
        if rate == 0 || channels == 0 {
            return Err(LoadError::InvalidRate);
        }
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(map_symphonia)?;
        Ok(Self {
            format,
            decoder,
            track_id,
            rate,
            channels,
            frames,
            pos: 0,
            anchor: None,
            pending: Vec::new(),
            pending_at: 0,
            scratch: Vec::new(),
            ended: false,
        })
    }

    pub(crate) fn rate(&self) -> u32 {
        self.rate
    }

    pub(crate) fn channels(&self) -> usize {
        self.channels
    }

    pub(crate) fn frames(&self) -> u64 {
        self.frames
    }

    /// Springt auf `frame` (höchstens bis zum Ende). Danach liefert `read` ab genau diesem Frame.
    pub(crate) fn seek(&mut self, frame: u64) -> Result<(), LoadError> {
        let frame = frame.min(self.frames);
        self.pending.clear();
        self.pending_at = 0;
        self.pos = frame;
        self.anchor = None;
        self.ended = frame >= self.frames;
        if self.ended {
            return Ok(());
        }
        let from = frame.saturating_sub(PREROLL);
        let ts = Timestamp::new(i64::try_from(from).map_err(|_| LoadError::Unsupported)?);
        let seeked = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Timestamp {
                ts,
                track_id: self.track_id,
            },
        );
        self.decoder.reset();
        match seeked {
            Ok(_) => {
                self.anchor = Some(frame);
                Ok(())
            }
            Err(e) => {
                self.ended = true;
                Err(map_symphonia(e))
            }
        }
    }

    /// Hängt bis zu `frames` Frames in der Kanalzahl der Datei (verschränkt) an `out` und
    /// liefert ihre Zahl. Weniger als gefragt heißt Dateiende, oder die deklarierte Länge ist
    /// erreicht (mehr liefert der Strom nicht, wie der Lader nichts darüber kennt).
    pub(crate) fn read(&mut self, frames: usize, out: &mut Vec<f32>) -> usize {
        let ch = self.channels;
        let mut got = 0;
        while got < frames && self.pos < self.frames {
            if self.pending_at >= self.pending.len() && !self.next_packet() {
                break;
            }
            let avail = (self.pending.len() - self.pending_at) / ch;
            let n = avail
                .min(frames - got)
                .min(usize::try_from(self.frames - self.pos).unwrap_or(usize::MAX));
            out.extend_from_slice(&self.pending[self.pending_at..self.pending_at + n * ch]);
            self.pending_at += n * ch;
            self.pos += n as u64;
            got += n;
        }
        got
    }

    /// Dekodiert das nächste Paket der Spur nach `pending`, verwirft dabei Frames vor `pos`.
    /// `false` am Ende des Stroms oder bei einem nicht behebbaren Fehler.
    fn next_packet(&mut self) -> bool {
        if self.ended {
            return false;
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(p)) => p,
                _ => {
                    self.ended = true;
                    return false;
                }
            };
            if packet.track_id != self.track_id {
                continue;
            }
            let buf = match self.decoder.decode(&packet) {
                Ok(buf) => buf,
                // Ein kaputtes Paket überspringen, wie der Lader.
                Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
                Err(_) => {
                    self.ended = true;
                    return false;
                }
            };
            if buf.spec().channels().count() != self.channels || buf.frames() == 0 {
                continue;
            }
            buf.copy_to_vec_interleaved::<f32>(&mut self.scratch);
            let decoded = self.scratch.len() / self.channels;
            // Erster Frame dieses Pakets nach dem Abschneiden von Verzögerung (negative Zeit).
            let start = packet
                .pts
                .get()
                .saturating_add(i64::try_from(packet.trim_start.get()).unwrap_or(0))
                .max(0) as u64;
            let mut skip = 0;
            if self.anchor.take().is_some() {
                if start > self.pos {
                    // Die Suche landete hinter dem Ziel: Position nicht herstellbar.
                    self.ended = true;
                    return false;
                }
                skip = (self.pos - start) as usize;
            }
            if skip >= decoded {
                // Das ganze Paket liegt vor dem Ziel.
                self.anchor = Some(self.pos);
                continue;
            }
            std::mem::swap(&mut self.pending, &mut self.scratch);
            self.pending_at = skip * self.channels;
            return true;
        }
    }
}
