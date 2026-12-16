//! Rendert den Demo Beat offline in eine WAV Datei.
//! Aufruf  cargo run --release --bin render out.wav 4 128
//! Argumente sind Dateiname, Anzahl Takte und BPM, alle optional.

use rustdaw_engine::{Command, STEPS, demo_engine};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "beat.wav".to_string());
    let bars: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(4);
    let bpm: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(120.0);

    let sr = 44100u32;
    let (mut engine, mut tx) = demo_engine(sr as f32);
    tx.send(Command::SetBpm(bpm)).unwrap();
    tx.send(Command::Play).unwrap();

    let frames_per_step = 60.0 / bpm as f64 / 4.0 * sr as f64;
    let total_frames = (frames_per_step * (STEPS * bars) as f64) as usize;

    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: sr,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("WAV Datei nicht beschreibbar");

    let mut block = vec![0.0f32; 2 * 512];
    let mut done = 0;
    let mut peak = 0.0f32;
    while done < total_frames {
        let frames = (total_frames - done).min(512);
        let slice = &mut block[..frames * 2];
        engine.render(slice);
        for &s in slice.iter() {
            peak = peak.max(s.abs());
            writer.write_sample((s * i16::MAX as f32) as i16).unwrap();
        }
        done += frames;
    }
    writer.finalize().unwrap();
    println!(
        "{} geschrieben, {} Takte bei {} BPM, Spitzenpegel {:.2}",
        path, bars, bpm, peak
    );
}
