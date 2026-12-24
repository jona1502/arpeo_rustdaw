//! Eine Plugin Instanz als fremder Effekt der Engine (ADR 0057): verbindet
//! [`rustdaw_plugins::client::PluginAudio`] mit [`ExternalFx`].
//!
//! Alles hier läuft im Audio Thread: keine Allokation, keine Sperre, gewartet wird nur auf den Host
//! Prozess und nie länger als die Frist.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rustdaw_engine::{ExternalControl, ExternalFx, ExternalNote, ExternalTransport};
use rustdaw_model::PPQ;
use rustdaw_plugins::client::{Control, Note, PluginAudio, Processed, Transport};

/// Größtes Stück, das die Engine an einen Insert gibt.
pub const PIECE: usize = 256;
/// Anteil der Dauer eines Stücks, den ein Plugin im Betrieb höchstens brauchen darf.
const SHARE: f64 = 0.8;
/// So viel Zeit bekommt auch ein winziges Stück (Schleifennaht, Stufe einer Lane): der Weg in den
/// anderen Prozess und zurück dauert unabhängig von der Länge.
const SHORTEST: Duration = Duration::from_millis(1);
/// Frist je Stück beim Rendern in eine Datei.
const OFFLINE: Duration = Duration::from_secs(30);

/// Kennung des Platzhalters für ein Instrument, das nicht bereit ist.
pub const SILENT_TOKEN: u64 = u64::MAX;

static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

/// Eine neue Kennung für die Engine, einmalig je Programmlauf.
pub fn next_token() -> u64 {
    NEXT_TOKEN.fetch_add(1, Ordering::Relaxed)
}

/// Der Trockenweg eines Plugins mit Latenz: fällt ein Stück aus, bleibt das Signal an seinem Platz.
struct DryLine {
    ring: Box<[[f32; 2]]>,
    at: usize,
}

impl DryLine {
    fn new(frames: usize) -> Self {
        Self {
            ring: vec![[0.0; 2]; frames].into_boxed_slice(),
            at: 0,
        }
    }

    /// Verzögert `left` und `right` um die Länge der Leitung, ohne Leitung bleiben sie.
    fn run(&mut self, left: &mut [f32], right: &mut [f32]) {
        let len = self.ring.len();
        for (l, r) in left.iter_mut().zip(right) {
            if let Some(cell) = self.ring.get_mut(self.at) {
                let old = std::mem::replace(cell, [*l, *r]);
                [*l, *r] = old;
                self.at = (self.at + 1) % len;
            }
        }
    }
}

/// Eine Plugin Instanz in einer Insert Kette.
pub struct HostedFx {
    token: u64,
    audio: PluginAudio,
    latency: usize,
    instrument: bool,
    rate: f64,
    offline: bool,
    dry: DryLine,
    input: [Box<[f32; PIECE]>; 2],
}

impl HostedFx {
    /// Verpackt die Audio Hälfte einer Instanz. `offline` gibt ihr beim Rendern lange Fristen.
    pub fn new(
        audio: PluginAudio,
        latency: u32,
        instrument: bool,
        rate: u32,
        offline: bool,
    ) -> Self {
        Self {
            token: next_token(),
            audio,
            latency: latency as usize,
            instrument,
            rate: f64::from(rate.max(1)),
            offline,
            dry: DryLine::new(latency as usize),
            input: [Box::new([0.0; PIECE]), Box::new([0.0; PIECE])],
        }
    }

    fn timeout(&self, frames: usize) -> Duration {
        if self.offline {
            OFFLINE
        } else {
            Duration::from_secs_f64(frames as f64 / self.rate * SHARE).max(SHORTEST)
        }
    }
}

impl ExternalFx for HostedFx {
    fn token(&self) -> u64 {
        self.token
    }

    fn latency_samples(&self) -> usize {
        self.latency
    }

    fn takes_notes(&self) -> bool {
        self.instrument
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.process_keyed(left, right, None);
    }

    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
    ) {
        let pieces = left.chunks_mut(PIECE).zip(right.chunks_mut(PIECE));
        for (i, (left, right)) in pieces.enumerate() {
            let n = left.len().min(right.len());
            let range = i * PIECE..i * PIECE + n;
            let key = key.and_then(|(l, r)| Some([l.get(range.clone())?, r.get(range)?]));
            let (left, right) = (&mut left[..n], &mut right[..n]);
            let timeout = self.timeout(n);
            let [in_l, in_r] = &mut self.input;
            let (in_l, in_r) = (&mut in_l[..n], &mut in_r[..n]);
            in_l.copy_from_slice(left);
            in_r.copy_from_slice(right);
            let done =
                self.audio
                    .process_keyed([in_l, in_r], key, [&mut *left, &mut *right], timeout);
            // Die Leitung läuft immer mit, damit sie beim Ausfall das Richtige enthält.
            self.dry.run(in_l, in_r);
            if done != Processed::Wet {
                left.copy_from_slice(in_l);
                right.copy_from_slice(in_r);
            }
        }
    }

    fn tap(&mut self, output: usize, left: &mut [f32], right: &mut [f32]) {
        self.audio.extra(output, left, right);
    }

    fn note(&mut self, note: ExternalNote) {
        self.audio.note(Note {
            offset: note.offset,
            key: note.pitch,
            velocity: note.velocity,
            on: note.on,
        });
    }

    fn control(&mut self, control: ExternalControl) {
        self.audio.control(Control {
            offset: 0,
            number: control.number,
            value: control.value,
        });
    }

    fn all_notes_off(&mut self) {
        self.audio.all_notes_off();
    }

    fn set_param(&mut self, id: u32, value: f32) -> bool {
        self.audio.automate(id, value)
    }

    fn set_transport(&mut self, t: ExternalTransport) {
        let ppq = PPQ as f64;
        self.audio.set_transport(Transport {
            playing: t.playing,
            tempo: self.rate * 60.0 / (t.samples_per_tick * ppq),
            beats: t.ticks / ppq,
            seconds: t.seconds,
        });
    }
}

/// Hält den Platz eines Instruments, das noch lädt oder fehlt: die Spur schweigt, statt mit dem
/// eingebauten Klang zu spielen.
pub struct SilentInstrument;

impl ExternalFx for SilentInstrument {
    fn token(&self) -> u64 {
        SILENT_TOKEN
    }
    fn latency_samples(&self) -> usize {
        0
    }
    fn takes_notes(&self) -> bool {
        true
    }
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
    fn note(&mut self, _note: ExternalNote) {}
    fn all_notes_off(&mut self) {}
    fn set_param(&mut self, _id: u32, _value: f32) -> bool {
        false
    }
    fn set_transport(&mut self, _transport: ExternalTransport) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dry_line_delays_by_its_length_and_passes_without_one() {
        let mut line = DryLine::new(3);
        let (mut l, mut r) = ([1.0, 2.0, 3.0, 4.0, 5.0], [6.0, 7.0, 8.0, 9.0, 1.0]);
        line.run(&mut l, &mut r);
        assert_eq!(l, [0.0, 0.0, 0.0, 1.0, 2.0]);
        assert_eq!(r, [0.0, 0.0, 0.0, 6.0, 7.0]);
        let (mut l, mut r) = ([1.0], [2.0]);
        DryLine::new(0).run(&mut l, &mut r);
        assert_eq!((l, r), ([1.0], [2.0]));
    }

    #[test]
    fn tokens_are_never_used_twice() {
        let (a, b) = (next_token(), next_token());
        assert!(a != b && a != SILENT_TOKEN && b != SILENT_TOKEN);
    }
}
