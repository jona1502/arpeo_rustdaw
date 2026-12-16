//! Rendert den Demo Beat offline in eine WAV Datei.
//! Aufruf  cargo run --release --bin render out.wav 4 128 16
//! Argumente sind Dateiname, Anzahl Takte, BPM und Bittiefe (16, 24 oder 32 Float), alle optional.

use rustdaw_app::offline::render_aligned;
use rustdaw_engine::{Command, STEPS, demo_engine};
use rustdaw_io::{WavFormat, write_wav};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "beat.wav".to_string());
    let bars: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(4);
    let bpm: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let format = match args.next().as_deref() {
        None | Some("16") => WavFormat::Pcm16,
        Some("24") => WavFormat::Pcm24,
        Some("32") => WavFormat::Float32,
        Some(other) => {
            eprintln!("Bittiefe {other} unbekannt, erlaubt sind 16, 24 und 32");
            std::process::exit(2);
        }
    };

    let sr = 44100u32;
    let (mut engine, mut tx) = demo_engine(sr as f32);
    tx.send(Command::SetBpm(bpm)).unwrap();
    tx.send(Command::Play).unwrap();

    let frames_per_step = 60.0 / bpm as f64 / 4.0 * sr as f64;
    let total_frames = (frames_per_step * (STEPS * bars) as f64) as usize;

    // Latenz des Begrenzers ist ausgeglichen, die Datei beginnt mit dem ersten Step
    let buffer = render_aligned(&mut engine, sr, total_frames);
    let peak = buffer
        .left
        .iter()
        .chain(&buffer.right)
        .fold(0.0f32, |p, s| p.max(s.abs()));
    if let Err(e) = write_wav(&path, &buffer, format) {
        eprintln!("{path}: {e}");
        std::process::exit(1);
    }
    println!(
        "{} geschrieben, {} Takte bei {} BPM, Spitzenpegel {:.2}",
        path, bars, bpm, peak
    );
}
