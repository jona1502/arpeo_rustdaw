//! Offline Rendering der Engine, ausgerichtet um ihre Latenz (Begrenzer und Inserts).

use rustdaw_engine::Engine;
use rustdaw_io::AudioBuffer;

/// Blockgröße beim Rendern in Frames.
const BLOCK_FRAMES: usize = 512;

/// Rendert `frames` Frames und gleicht die Latenz der Engine aus.
///
/// Die Engine liefert zuerst `latency_samples()` Frames Stille. Es werden so viele Frames mehr
/// gerendert und vorn verworfen, damit der Ton an der richtigen Stelle beginnt und die Datei
/// genau `frames` Frames lang ist.
pub fn render_aligned(engine: &mut Engine, sample_rate: u32, frames: usize) -> AudioBuffer {
    // Erst Plan und Befehle übernehmen, sonst fehlt die Latenz ihrer Inserts.
    engine.prepare();
    let latency = engine.latency_samples();
    let total = frames + latency;
    let mut left = Vec::with_capacity(frames);
    let mut right = Vec::with_capacity(frames);
    let mut block = vec![0.0f32; 2 * BLOCK_FRAMES];
    let mut done = 0;
    while done < total {
        let n = (total - done).min(BLOCK_FRAMES);
        let slice = &mut block[..n * 2];
        engine.render(slice);
        // Die ersten `latency` Frames sind der Vorlauf der Engine und fallen weg
        for i in latency.saturating_sub(done)..n {
            left.push(slice[2 * i]);
            right.push(slice[2 * i + 1]);
        }
        done += n;
    }
    AudioBuffer {
        sample_rate,
        left,
        right,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::{Command, demo_engine};

    const SR: u32 = 44_100;
    const FRAMES: usize = 8_192;

    fn playing_engine() -> Engine {
        let (engine, mut tx) = demo_engine(SR as f32);
        tx.send(Command::Play).unwrap();
        // Sender lebt nur kurz, Befehle liegen schon im Kanal
        engine
    }

    /// Erster Frame, dessen Betrag über der Schwelle liegt.
    fn onset(buf: &AudioBuffer) -> usize {
        buf.left
            .iter()
            .zip(&buf.right)
            .position(|(l, r)| l.abs().max(r.abs()) > 1e-4)
            .expect("kein Signal")
    }

    /// Rohausgabe der Engine ohne Ausgleich.
    fn render_raw(engine: &mut Engine, frames: usize) -> AudioBuffer {
        let mut out = vec![0.0f32; frames * 2];
        engine.render(&mut out);
        AudioBuffer {
            sample_rate: SR,
            left: out.iter().step_by(2).copied().collect(),
            right: out.iter().skip(1).step_by(2).copied().collect(),
        }
    }

    #[test]
    fn output_has_requested_length() {
        let mut engine = playing_engine();
        let buf = render_aligned(&mut engine, SR, FRAMES + 3);
        assert_eq!(buf.sample_rate, SR);
        assert_eq!(buf.left.len(), FRAMES + 3);
        assert_eq!(buf.right.len(), FRAMES + 3);
    }

    #[test]
    fn latency_silence_is_removed_from_the_start() {
        let mut raw_engine = playing_engine();
        let latency = raw_engine.latency_samples();
        assert!(latency > 0, "Test setzt Latenz voraus");
        let raw = render_raw(&mut raw_engine, FRAMES);
        assert!(onset(&raw) >= latency, "Rohausgabe beginnt nach der Latenz");

        let mut engine = playing_engine();
        let aligned = render_aligned(&mut engine, SR, FRAMES);
        assert!(onset(&aligned) < latency, "Beat beginnt bei Frame 0");
    }

    #[test]
    fn aligned_output_is_raw_output_shifted_by_latency() {
        let mut raw_engine = playing_engine();
        let latency = raw_engine.latency_samples();
        let raw = render_raw(&mut raw_engine, FRAMES + latency);

        let mut engine = playing_engine();
        let aligned = render_aligned(&mut engine, SR, FRAMES);
        assert_eq!(aligned.left, raw.left[latency..]);
        assert_eq!(aligned.right, raw.right[latency..]);
    }

    #[test]
    fn zero_frames_gives_empty_buffer() {
        let mut engine = playing_engine();
        let buf = render_aligned(&mut engine, SR, 0);
        assert!(buf.left.is_empty() && buf.right.is_empty());
    }
}
