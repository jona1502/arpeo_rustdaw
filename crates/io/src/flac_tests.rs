use std::io::Cursor;
use std::path::PathBuf;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use super::*;
use crate::write::Rng;
use crate::{WavFormat, load_audio, write_wav_with};

const RATE: u32 = 48_000;

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("arpeo-ioflac-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Kodiert die Kanäle im Speicher, Block für Block.
fn encode(channels: &[Vec<i32>], bits: u32, rate: u32) -> Vec<u8> {
    let mut file = Cursor::new(Vec::new());
    let mut encoder = Encoder::new(&mut file, channels.len(), bits, rate).unwrap();
    let n = channels[0].len();
    for at in (0..n).step_by(BLOCK) {
        let block: Vec<Vec<i32>> = channels
            .iter()
            .map(|c| c[at..(at + BLOCK).min(n)].to_vec())
            .collect();
        encoder.block(&block).unwrap();
    }
    encoder.finish().unwrap();
    file.into_inner()
}

/// Dekodiert mit symphonia und prüft dabei die MD5 Summe aus `STREAMINFO`.
fn decode(data: Vec<u8>, bits: u32) -> (u32, Vec<Vec<i32>>) {
    let stream = MediaSourceStream::new(Box::new(Cursor::new(data)), Default::default());
    let mut hint = Hint::new();
    hint.with_extension("flac");
    let mut format = symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap();
    let track = format.default_track(TrackType::Audio).unwrap();
    let params = track
        .codec_params
        .as_ref()
        .unwrap()
        .audio()
        .unwrap()
        .clone();
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default().verify(true))
        .unwrap();
    let mut channels = vec![Vec::new(); params.channels.as_ref().unwrap().count()];
    let mut chunk: Vec<i32> = Vec::new();
    while let Some(packet) = format.next_packet().unwrap() {
        let buffer = decoder.decode(&packet).unwrap();
        buffer.copy_to_vec_interleaved(&mut chunk);
        for (i, &s) in chunk.iter().enumerate() {
            // symphonia liefert linksbündig in 32 Bit.
            let at = i % channels.len();
            channels[at].push(s >> (32 - bits));
        }
    }
    assert_eq!(decoder.finalize().verify_ok, Some(true), "MD5");
    (params.sample_rate.unwrap(), channels)
}

fn roundtrip(channels: &[Vec<i32>], bits: u32) -> usize {
    let data = encode(channels, bits, RATE);
    let len = data.len();
    let (rate, got) = decode(data, bits);
    assert_eq!(rate, RATE);
    assert_eq!(got.len(), channels.len());
    for (k, (got, want)) in got.iter().zip(channels).enumerate() {
        assert_eq!(got.len(), want.len(), "{bits} Bit, Länge Kanal {k}");
        assert!(got == want, "{bits} Bit, Samples Kanal {k}");
    }
    len
}

/// Gleichverteiltes Rauschen bis zum Anschlag.
fn noise(n: usize, bits: u32, seed: u64) -> Vec<i32> {
    let mut rng = Rng(seed);
    let top = 1i64 << (bits - 1);
    let mut v: Vec<i32> = (0..n)
        .map(|_| ((rng.next_u64() % (2 * top) as u64) as i64 - top) as i32)
        .collect();
    // Die Ränder kommen sicher vor.
    v[0] = (top - 1) as i32;
    v[1] = -top as i32;
    v
}

fn sine(n: usize, bits: u32, hz: f64) -> Vec<i32> {
    let top = f64::from((1u32 << (bits - 1)) - 1);
    (0..n)
        .map(|i| (0.8 * top * (i as f64 * hz * std::f64::consts::TAU / 48_000.0).sin()) as i32)
        .collect()
}

#[test]
fn checksums_match_the_known_values() {
    assert_eq!(crc8(b"123456789"), 0xF4);
    assert_eq!(crc16(b"123456789"), 0xFEE8);
    let md5 = |data: &[u8]| {
        let mut m = Md5::new();
        m.update(data);
        m.finish()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    };
    assert_eq!(md5(b""), "d41d8cd98f00b204e9800998ecf8427e");
    assert_eq!(md5(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
    assert_eq!(md5(&[b'a'; 200]), "887f30b43b2867f4a9accceee7d16e6c");
}

#[test]
fn silence_is_tiny() {
    for bits in [16, 24] {
        let len = roundtrip(&[vec![0; 10_000], vec![0; 10_000]], bits);
        assert!(len < 100, "{len} Bytes");
    }
}

#[test]
fn full_scale_noise_survives_and_barely_grows() {
    for bits in [16, 24] {
        let n = 3 * BLOCK + 17;
        let len = roundtrip(&[noise(n, bits, 1), noise(n, bits, 2)], bits);
        let raw = 2 * n * bits as usize / 8;
        assert!(len < raw + 200, "{len} statt {raw}");
    }
}

#[test]
fn a_sine_is_compressed() {
    for bits in [16, 24] {
        let n = 20_000;
        let len = roundtrip(&[sine(n, bits, 440.0), sine(n, bits, 660.0)], bits);
        assert!(len < n * bits as usize / 8 * 3 / 2, "{bits} Bit: {len}");
    }
}

#[test]
fn opposite_and_equal_channels_survive_the_stereo_decorrelation() {
    for bits in [16, 24] {
        let l = noise(BLOCK + 5, bits, 3);
        // Die Differenz braucht hier das zusätzliche Bit.
        let inverted: Vec<i32> = l.iter().map(|&x| (-x).min((1 << (bits - 1)) - 1)).collect();
        roundtrip(&[l.clone(), inverted], bits);
        let same = roundtrip(&[l.clone(), l.clone()], bits);
        assert!(same < (BLOCK + 5) * bits as usize / 8 + 200, "{same}");
    }
}

#[test]
fn mono_files_work() {
    for bits in [16, 24] {
        roundtrip(&[sine(9_000, bits, 100.0)], bits);
        roundtrip(&[noise(100, bits, 4)], bits);
    }
}

#[test]
fn short_last_blocks_and_tiny_files_work() {
    for n in [1, 2, 5, 15, 64, 4095, 4096, 4097, 2 * BLOCK + 1] {
        roundtrip(&[sine(n, 16, 1_000.0), sine(n, 16, 50.0)], 16);
    }
}

#[test]
fn frame_numbers_beyond_one_byte_and_unlisted_rates_work() {
    let n = 2_100 * BLOCK;
    roundtrip(&[vec![5; n]], 16);
    let data = encode(&[sine(5_000, 24, 10.0)], 24, 12_345);
    assert_eq!(decode(data, 24).0, 12_345);
}

#[test]
fn the_file_carries_the_same_samples_as_the_wav_of_that_depth() {
    let dir = temp_dir("same");
    let tone = |hz: f32| -> Vec<f32> {
        (0..10_000)
            .map(|i| 0.7 * (i as f32 * hz * std::f32::consts::TAU / RATE as f32).sin())
            .collect()
    };
    let buffer = AudioBuffer {
        sample_rate: RATE,
        left: tone(440.0),
        right: tone(330.0),
    };
    for (depth, format) in [
        (FlacDepth::Bits16, WavFormat::Pcm16),
        (FlacDepth::Bits24, WavFormat::Pcm24),
    ] {
        for dither in [true, false] {
            let options = WriteOptions { dither, seed: 9 };
            let flac = dir.join("a.flac");
            let wav = dir.join("a.wav");
            write_flac(&flac, &buffer, depth, &options).unwrap();
            write_wav_with(&wav, &buffer, format, &options).unwrap();
            assert_eq!(
                load_audio(&flac, RATE).unwrap(),
                load_audio(&wav, RATE).unwrap(),
                "{depth:?} {dither}"
            );
        }
    }
}

#[test]
fn errors_leave_no_file() {
    let dir = temp_dir("errors");
    let path = dir.join("a.flac");
    let mut buffer = AudioBuffer {
        sample_rate: RATE,
        left: vec![0.0; 10],
        right: vec![0.0; 9],
    };
    let options = WriteOptions::default();
    assert!(matches!(
        write_flac(&path, &buffer, FlacDepth::Bits16, &options),
        Err(WriteError::LengthMismatch)
    ));
    buffer.right.push(0.0);
    buffer.sample_rate = 2_000_000;
    assert!(matches!(
        write_flac(&path, &buffer, FlacDepth::Bits16, &options),
        Err(WriteError::InvalidRate)
    ));
    buffer.sample_rate = RATE;
    std::fs::create_dir(&path).unwrap();
    assert!(write_flac(&path, &buffer, FlacDepth::Bits24, &options).is_err());
    let names: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["a.flac"], "keine Zwischendatei");
}
