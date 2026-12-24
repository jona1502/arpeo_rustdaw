//! Eingangs Monitoring: das Signal des Eingabegeräts in den Bus einer Plan Spur (ADR 0027).
//!
//! Der Eingabe Callback der app (ein Audio Thread) schreibt über [`MonitorInput::push`] Stereo
//! Frames in einen vorab angelegten `rtrb` Ring, die Engine (der Ausgabe Audio Thread) liest sie
//! je Stück und mischt sie in den Bus jeder überwachten Spur, also vor deren Insert Kette und
//! Fader. Welche Spuren überwacht werden, steht als Bitmaske in einem Atomic, gesetzt über
//! [`MonitorControl`]. Nichts davon sperrt, allokiert, gibt etwas aus oder paniked.
//!
//! **Drift.** Eingang und Ausgang laufen auf getrennten Uhren. Damit der Abstand nicht
//! wächst, verwirft die Engine bei mehr als [`MAX_LAG_FRAMES`] Frames im Ring die ältesten bis auf
//! [`TARGET_LAG_FRAMES`] (gezählt in [`MonitorStats::dropped`]). Läuft der Ring leer, hält sie
//! das letzte Frame und wartet, bis wieder zwei Stücke da sind (gezählt in
//! [`MonitorStats::underrun`]). Ist der Ring voll, verwirft der Eingang den Rest (gezählt in
//! [`MonitorStats::overflow`]). Ohne überwachte Spur leert die Engine den Ring und der Eingang
//! schreibt nichts.

use rtrb::{Consumer, Producer, RingBuffer};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::plan_mix::PLAN_MIX_TRACKS;

/// Spuren je Wort der Maske.
const WORD_BITS: usize = u64::BITS as usize;

/// Wie viele `u64` die Maske der Plan Spuren mit Bus braucht, ein Bit je Spur.
pub(crate) const MASK_WORDS: usize = PLAN_MIX_TRACKS.div_ceil(WORD_BITS);

/// Die ueberwachten Plan Spuren, Bit `i % 64` im Wort `i / 64`.
pub(crate) type MonitorMask = [u64; MASK_WORDS];

/// Ob keine Spur in der Maske steht.
pub(crate) fn mask_is_empty(mask: &MonitorMask) -> bool {
    mask.iter().all(|&w| w == 0)
}

/// Die Spuren in der Maske, aufsteigend.
pub(crate) fn mask_tracks(mask: MonitorMask) -> impl Iterator<Item = usize> {
    (0..PLAN_MIX_TRACKS).filter(move |&t| mask_has(&mask, t))
}

/// Nimmt die Spur aus der Maske.
pub(crate) fn mask_clear(mask: &mut MonitorMask, track: usize) {
    if let Some(word) = mask.get_mut(track / WORD_BITS) {
        *word &= !(1u64 << (track % WORD_BITS));
    }
}

/// Ob die Spur `track` in der Maske steht.
pub(crate) fn mask_has(mask: &MonitorMask, track: usize) -> bool {
    let word = mask.get(track / WORD_BITS);
    word.is_some_and(|w| w & (1u64 << (track % WORD_BITS)) != 0)
}

/// Stereo Frames, die der Ring fasst.
pub const MONITOR_FRAMES: usize = 1 << 13;

/// Ab so vielen Frames im Ring verwirft die Engine die ältesten (etwa 43 ms bei 48 kHz).
pub const MAX_LAG_FRAMES: usize = 2048;

/// So viele Frames bleiben nach dem Verwerfen im Ring (etwa 11 ms bei 48 kHz).
pub const TARGET_LAG_FRAMES: usize = 512;

/// Zähler des Monitorings, jeweils in Frames.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MonitorStats {
    /// Vom Eingang verworfen, weil der Ring voll war.
    pub overflow: u64,
    /// Von der Engine mit gehaltenem Frame überbrückt, weil der Ring leer war.
    pub underrun: u64,
    /// Von der Engine verworfen, weil der Abstand zu groß wurde (Drift).
    pub dropped: u64,
}

#[derive(Debug, Default)]
struct Shared {
    /// Bit `i % 64` im Wort `i / 64` gesetzt: Plan Spur `i` wird überwacht.
    mask: [AtomicU64; MASK_WORDS],
    overflow: AtomicU64,
    underrun: AtomicU64,
    dropped: AtomicU64,
}

impl Shared {
    fn load_mask(&self) -> MonitorMask {
        let mut mask = [0; MASK_WORDS];
        for (m, w) in mask.iter_mut().zip(&self.mask) {
            *m = w.load(Ordering::Relaxed);
        }
        mask
    }
}

/// Schreibseite für den Eingabe Callback.
#[derive(Debug)]
pub struct MonitorInput {
    producer: Producer<f32>,
    shared: Arc<Shared>,
}

/// Schalter und Zähler für die Oberfläche und die app, in jedem Thread.
#[derive(Clone, Debug)]
pub struct MonitorControl {
    shared: Arc<Shared>,
}

/// Leseseite, gehört der Engine (Audio Thread).
#[derive(Debug)]
pub(crate) struct MonitorReader {
    consumer: Consumer<f32>,
    shared: Arc<Shared>,
    /// Ob genug Vorrat da ist, um zu spielen.
    primed: bool,
    /// Das zuletzt gespielte Frame, für den Fall eines leeren Rings.
    held: [f32; 2],
}

/// Legt Ring und gemeinsamen Zustand an, ausserhalb des Audio Threads.
pub(crate) fn monitor_pair() -> (MonitorInput, MonitorControl, MonitorReader) {
    let (producer, consumer) = RingBuffer::new(2 * MONITOR_FRAMES);
    let shared = Arc::new(Shared::default());
    (
        MonitorInput {
            producer,
            shared: Arc::clone(&shared),
        },
        MonitorControl {
            shared: Arc::clone(&shared),
        },
        MonitorReader {
            consumer,
            shared,
            primed: false,
            held: [0.0; 2],
        },
    )
}

impl MonitorInput {
    /// Legt einen Block interleaved Samples von `channels` Kanälen als Stereo Frames in den Ring:
    /// ein Kanal geht auf beide Seiten, sonst die ersten beiden. Ohne überwachte Spur passiert
    /// nichts. Was nicht mehr hineinpasst, geht verloren und wird gezählt.
    pub fn push(&mut self, data: &[f32], channels: usize) {
        if channels == 0 || mask_is_empty(&self.shared.load_mask()) {
            return;
        }
        let frames = data.len() / channels;
        let fit = (self.producer.slots() / 2).min(frames);
        if fit < frames {
            // `as` ist verlustfrei, `usize` hat hoechstens 64 Bit.
            let lost = (frames - fit) as u64;
            self.shared.overflow.fetch_add(lost, Ordering::Relaxed);
        }
        if fit == 0 {
            return;
        }
        let Ok(chunk) = self.producer.write_chunk_uninit(2 * fit) else {
            return; // kann nicht vorkommen, fit passt in den Ring
        };
        let right = usize::from(channels > 1);
        chunk.fill_from_iter(
            data.chunks_exact(channels)
                .take(fit)
                .flat_map(|f| [f[0], f[right]]),
        );
    }
}

impl MonitorControl {
    /// Schaltet die Überwachung der Plan Spur `track` (Index im Plan). Spuren ab
    /// `PLAN_MIX_TRACKS` haben keinen Bus und werden ignoriert.
    pub fn set_track(&self, track: usize, on: bool) {
        let Some(word) = self.shared.mask.get(track / WORD_BITS) else {
            return;
        };
        let bit = 1u64 << (track % WORD_BITS);
        if on {
            word.fetch_or(bit, Ordering::Relaxed);
        } else {
            word.fetch_and(!bit, Ordering::Relaxed);
        }
    }

    /// Ob die Plan Spur überwacht wird.
    pub fn is_monitored(&self, track: usize) -> bool {
        self.shared
            .mask
            .get(track / WORD_BITS)
            .is_some_and(|w| w.load(Ordering::Relaxed) & (1u64 << (track % WORD_BITS)) != 0)
    }

    /// Die Zähler seit dem Anlegen.
    pub fn stats(&self) -> MonitorStats {
        MonitorStats {
            overflow: self.shared.overflow.load(Ordering::Relaxed),
            underrun: self.shared.underrun.load(Ordering::Relaxed),
            dropped: self.shared.dropped.load(Ordering::Relaxed),
        }
    }
}

impl MonitorReader {
    /// Füllt `l` und `r` mit den nächsten Frames des Eingangs und liefert die Maske der
    /// überwachten Spuren. Bei Maske 0 bleiben `l` und `r` unberührt.
    pub(crate) fn pull(&mut self, l: &mut [f32], r: &mut [f32]) -> MonitorMask {
        let mask = self.shared.load_mask();
        let mut avail = self.consumer.slots() / 2;
        if mask_is_empty(&mask) {
            self.skip(avail);
            self.primed = false;
            return [0; MASK_WORDS];
        }
        let n = l.len().min(r.len());
        if avail > MAX_LAG_FRAMES {
            let drop = avail - TARGET_LAG_FRAMES;
            self.skip(drop);
            avail -= drop;
            self.shared
                .dropped
                .fetch_add(drop as u64, Ordering::Relaxed);
        }
        if !self.primed {
            if avail < 2 * n {
                l.fill(0.0);
                r.fill(0.0);
                return mask;
            }
            self.primed = true;
        }
        let take = avail.min(n);
        if let Ok(chunk) = self.consumer.read_chunk(2 * take) {
            let (a, b) = chunk.as_slices();
            for (i, s) in a.iter().chain(b.iter()).enumerate() {
                let (frame, side) = (i / 2, i % 2);
                let dst = if side == 0 { &mut *l } else { &mut *r };
                if let Some(d) = dst.get_mut(frame) {
                    *d = *s;
                }
            }
            chunk.commit_all();
        }
        if take > 0
            && let (Some(&hl), Some(&hr)) = (l.get(take - 1), r.get(take - 1))
        {
            self.held = [hl, hr];
        }
        if take < n {
            // Leer: das letzte Frame halten und beim naechsten Mal wieder Vorrat sammeln.
            for (dl, dr) in l.iter_mut().zip(r.iter_mut()).skip(take) {
                *dl = self.held[0];
                *dr = self.held[1];
            }
            self.shared
                .underrun
                .fetch_add((n - take) as u64, Ordering::Relaxed);
            self.primed = false;
        }
        mask
    }

    /// Wirft die ältesten `frames` Frames weg.
    fn skip(&mut self, frames: usize) {
        if frames > 0
            && let Ok(chunk) = self.consumer.read_chunk(2 * frames)
        {
            chunk.commit_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pull(reader: &mut MonitorReader, n: usize) -> (MonitorMask, Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; n], vec![0.0; n]);
        let mask = reader.pull(&mut l, &mut r);
        (mask, l, r)
    }

    #[test]
    fn without_a_monitored_track_nothing_is_written_and_the_ring_is_drained() {
        let (mut input, ctl, mut reader) = monitor_pair();
        input.push(&[0.5; 64], 2);
        assert!(mask_is_empty(&pull(&mut reader, 8).0));
        ctl.set_track(1, true);
        // Nichts blieb liegen: erst neue Frames füllen den Ring.
        input.push(&[0.25; 2 * 600], 2);
        let (mask, l, _) = pull(&mut reader, 256);
        assert_eq!(mask_tracks(mask).collect::<Vec<_>>(), [1]);
        assert!(l.iter().all(|&s| s == 0.25));
    }

    #[test]
    fn tracks_are_switched_by_index_and_out_of_range_is_ignored() {
        let (_input, ctl, _reader) = monitor_pair();
        let last = PLAN_MIX_TRACKS - 1;
        ctl.set_track(0, true);
        ctl.set_track(last, true);
        ctl.set_track(PLAN_MIX_TRACKS, true);
        assert!(ctl.is_monitored(0) && ctl.is_monitored(last));
        assert!(!ctl.is_monitored(PLAN_MIX_TRACKS) && !ctl.is_monitored(1));
        ctl.set_track(0, false);
        assert!(!ctl.is_monitored(0));
    }

    #[test]
    fn the_mask_spans_every_plan_track_across_word_boundaries() {
        let (mut input, ctl, mut reader) = monitor_pair();
        let tracks = [0, 1, 63, 64, 65, PLAN_MIX_TRACKS - 1];
        for t in tracks {
            ctl.set_track(t, true);
        }
        input.push(&[0.25; 2 * 600], 2);
        let (mask, _, _) = pull(&mut reader, 256);
        assert_eq!(mask_tracks(mask).collect::<Vec<_>>(), tracks);
        ctl.set_track(64, false);
        assert!(!ctl.is_monitored(64) && ctl.is_monitored(63) && ctl.is_monitored(65));
    }

    #[test]
    fn mono_goes_to_both_sides_and_more_channels_use_the_first_two() {
        let (mut input, ctl, mut reader) = monitor_pair();
        ctl.set_track(0, true);
        input.push(&[0.1, 0.2, 0.3, 0.4].repeat(300), 4);
        let (_, l, r) = pull(&mut reader, 8);
        assert!(l.iter().all(|&s| s == 0.1) && r.iter().all(|&s| s == 0.2));
        let (mut input, ctl, mut reader) = monitor_pair();
        ctl.set_track(0, true);
        input.push(&[0.7; 600], 1);
        let (_, l, r) = pull(&mut reader, 8);
        assert!(l.iter().all(|&s| s == 0.7) && r.iter().all(|&s| s == 0.7));
    }

    #[test]
    fn playing_waits_for_two_blocks_of_supply_then_holds_and_counts_an_underrun() {
        let (mut input, ctl, mut reader) = monitor_pair();
        ctl.set_track(0, true);
        input.push(&[0.5; 2 * 300], 2);
        // 300 Frames sind weniger als zwei Stücke zu 256: Stille, kein Zählen.
        let (mask, l, _) = pull(&mut reader, 256);
        assert_eq!(mask_tracks(mask).collect::<Vec<_>>(), [0]);
        assert!(l.iter().all(|&s| s == 0.0));
        assert_eq!(ctl.stats().underrun, 0);
        input.push(&[0.5; 2 * 300], 2);
        let (_, l, _) = pull(&mut reader, 256);
        assert!(l.iter().all(|&s| s == 0.5));
        // 344 Frames im Ring, das nächste Stück braucht 256, danach 88 und dann ist er leer.
        let _ = pull(&mut reader, 256);
        let (_, l, _) = pull(&mut reader, 256);
        assert!(l.iter().all(|&s| s == 0.5), "gehaltenes Frame");
        assert_eq!(ctl.stats().underrun, 256 - 88);
    }

    #[test]
    fn a_full_ring_drops_the_rest_and_counts_it() {
        let (mut input, ctl, _reader) = monitor_pair();
        ctl.set_track(0, true);
        input.push(&vec![0.1; 2 * (MONITOR_FRAMES + 100)], 2);
        assert_eq!(ctl.stats().overflow, 100);
    }

    #[test]
    fn too_much_lag_drops_the_oldest_frames_down_to_the_target() {
        let (mut input, ctl, mut reader) = monitor_pair();
        ctl.set_track(0, true);
        // Ein Rampensignal: das erste Frame nach dem Verwerfen zeigt, wie viel fehlt.
        let ramp: Vec<f32> = (0..4000).flat_map(|i| [i as f32; 2]).collect();
        input.push(&ramp, 2);
        let (_, l, _) = pull(&mut reader, 256);
        let dropped = 4000 - TARGET_LAG_FRAMES;
        assert_eq!(l[0], dropped as f32);
        assert_eq!(ctl.stats().dropped, dropped as u64);
    }
}
