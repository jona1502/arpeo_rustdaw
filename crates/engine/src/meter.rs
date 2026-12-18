//! Pegel je Spur und Master fuer die Oberflaeche, lock frei ueber Atomics.
//!
//! Die Engine misst in `render` je Stueck (hoechstens `LIMITER_BLOCK` Frames) Spitze und
//! Effektivwert jedes Kanals und schreibt sie als `f32::to_bits` in `AtomicU32` (Relaxed).
//! Die Bank wird einmal im Konstruktor der Engine angelegt und hat feste Groesse: ein Platz je
//! Spur, einer je Plan Spur bis `PLAN_MIX_TRACKS` und einer fuer den Master. Der Audio Thread allokiert nicht, sperrt nicht und gibt
//! nichts aus. Lesen darf jeder Thread ueber einen [`MeterReader`], den `Engine::meters`
//! liefert und der sich beliebig klonen laesst.
//!
//! Messpunkte: Spur nach den Inserts und nach Gain, Pan und Mute (Post Fader), Plan Spur nach
//! ihrem Fader (Pegel, Pan, Mute, Solo), Master nach dem Begrenzer, also genau das, was das
//! Geraet bekommt.
//!
//! * **Spitze** ist der groesste Betrag seit dem letzten [`MeterReader::take_track`] oder
//!   [`MeterReader::take_master`]. So geht zwischen zwei Abfragen keine Spitze verloren,
//!   egal wie klein die Bloecke sind. Die `peek` Varianten ([`MeterReader::track`],
//!   [`MeterReader::master`]) lesen, ohne zurueckzusetzen.
//! * **Effektivwert** ist die Wurzel eines einpolig geglaetteten Mittelwerts der Quadrate mit
//!   der Zeitkonstante [`RMS_TIME_MS`]. Je Stueck wird der Mittelwert der Quadrate gebildet
//!   und mit `1 - exp(-n / (tau * rate))` eingeblendet, die Zeitkonstante haengt also nicht
//!   von Block oder Stueckgroesse ab.
//! * **Clip** ist gesetzt, sobald seit dem letzten `take` eine Spitze [`CLIP_LEVEL`] erreicht hat.
//!
//! NaN und unendliche Werte zaehlen als Stille, die Anzeige bleibt immer endlich.

use rustdaw_dsp::sanitize::{flush_denormal, sanitize};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// Zeitkonstante des Effektivwerts in Millisekunden.
pub const RMS_TIME_MS: f32 = 300.0;
/// Ab diesem linearen Betrag gilt ein Sample als uebersteuert (0 dBFS).
pub const CLIP_LEVEL: f32 = 1.0;

/// Ein Satz Messwerte, linear (1.0 ist Vollaussteuerung).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MeterReading {
    /// Spitzenpegel links seit dem letzten `take`.
    pub peak_l: f32,
    /// Spitzenpegel rechts seit dem letzten `take`.
    pub peak_r: f32,
    /// Geglaetteter Effektivwert links.
    pub rms_l: f32,
    /// Geglaetteter Effektivwert rechts.
    pub rms_r: f32,
    /// Seit dem letzten `take` hat eine Spitze [`CLIP_LEVEL`] erreicht.
    pub clipped: bool,
}

/// Ein Platz der Bank, nur Atomics.
#[derive(Debug, Default)]
struct Slot {
    peak: [AtomicU32; 2],
    rms: [AtomicU32; 2],
    clip: AtomicBool,
}

impl Slot {
    fn read(&self) -> MeterReading {
        let [pl, pr] = &self.peak;
        let [rl, rr] = &self.rms;
        MeterReading {
            peak_l: f32::from_bits(pl.load(Ordering::Relaxed)),
            peak_r: f32::from_bits(pr.load(Ordering::Relaxed)),
            rms_l: f32::from_bits(rl.load(Ordering::Relaxed)),
            rms_r: f32::from_bits(rr.load(Ordering::Relaxed)),
            clipped: self.clip.load(Ordering::Relaxed),
        }
    }

    fn take(&self) -> MeterReading {
        let [pl, pr] = &self.peak;
        let [rl, rr] = &self.rms;
        MeterReading {
            peak_l: f32::from_bits(pl.swap(0, Ordering::Relaxed)),
            peak_r: f32::from_bits(pr.swap(0, Ordering::Relaxed)),
            rms_l: f32::from_bits(rl.load(Ordering::Relaxed)),
            rms_r: f32::from_bits(rr.load(Ordering::Relaxed)),
            clipped: self.clip.swap(false, Ordering::Relaxed),
        }
    }
}

/// Die Plaetze aller Spuren, dahinter die der Plan Spuren, der Master auf dem letzten Platz.
#[derive(Debug)]
struct Bank {
    slots: Box<[Slot]>,
    /// Anzahl der Spuren des Testmusters, ihre Plaetze liegen vorn.
    tracks: usize,
    /// Anzahl der Plan Spuren, ihre Plaetze folgen den Spuren.
    plan_tracks: usize,
}

/// Lesezugriff auf die Pegel, fuer jeden Thread. Klonen kopiert nur den `Arc`.
///
/// Es sollte genau einen Abnehmer geben, der `take_*` ruft (etwa den Poll der Oberflaeche),
/// sonst teilen sich mehrere Abnehmer die Spitzen. Weitere Leser nehmen `track` und `master`.
#[derive(Debug, Clone)]
pub struct MeterReader {
    bank: Arc<Bank>,
}

impl MeterReader {
    /// Anzahl der Spuren, die gemessen werden (ohne Master).
    pub fn track_count(&self) -> usize {
        self.bank.tracks
    }

    /// Anzahl der Plan Spuren mit Meter (Index wie `Plan::tracks`), in der Engine
    /// `PLAN_MIX_TRACKS`. Gemessen wird nach dem Fader der Plan Spur.
    pub fn plan_track_count(&self) -> usize {
        self.bank.plan_tracks
    }

    /// Liest eine Plan Spur, ohne zurueckzusetzen. `None` bei Spuren ohne Meter.
    pub fn plan_track(&self, track: usize) -> Option<MeterReading> {
        self.plan_slot(track).map(Slot::read)
    }

    /// Liest eine Plan Spur und setzt Spitze und Clip zurueck. `None` bei Spuren ohne Meter.
    pub fn take_plan_track(&self, track: usize) -> Option<MeterReading> {
        self.plan_slot(track).map(Slot::take)
    }

    /// Liest eine Spur, ohne zurueckzusetzen. `None` bei unbekannter Spur.
    pub fn track(&self, track: usize) -> Option<MeterReading> {
        self.track_slot(track).map(Slot::read)
    }

    /// Liest den Master, ohne zurueckzusetzen.
    pub fn master(&self) -> MeterReading {
        self.master_slot().map(Slot::read).unwrap_or_default()
    }

    /// Liest eine Spur und setzt Spitze und Clip zurueck. `None` bei unbekannter Spur.
    pub fn take_track(&self, track: usize) -> Option<MeterReading> {
        self.track_slot(track).map(Slot::take)
    }

    /// Liest den Master und setzt Spitze und Clip zurueck.
    pub fn take_master(&self) -> MeterReading {
        self.master_slot().map(Slot::take).unwrap_or_default()
    }

    fn track_slot(&self, track: usize) -> Option<&Slot> {
        if track < self.track_count() {
            self.bank.slots.get(track)
        } else {
            None
        }
    }

    fn plan_slot(&self, track: usize) -> Option<&Slot> {
        if track < self.bank.plan_tracks {
            self.bank.slots.get(self.bank.tracks + track)
        } else {
            None
        }
    }

    fn master_slot(&self) -> Option<&Slot> {
        self.bank.slots.last()
    }
}

/// Werte eines Stuecks fuer einen Platz, wird im Audio Thread auf dem Stack gesammelt.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ChunkStats {
    peak: [f32; 2],
    sum_sq: [f32; 2],
}

impl ChunkStats {
    /// Nimmt einen Stereo Frame auf.
    #[inline]
    pub(crate) fn add(&mut self, l: f32, r: f32) {
        let [pl, pr] = &mut self.peak;
        let [sl, sr] = &mut self.sum_sq;
        let (l, r) = (sanitize(l).abs(), sanitize(r).abs());
        *pl = pl.max(l);
        *pr = pr.max(r);
        *sl += l * l;
        *sr += r * r;
    }
}

/// Schreibseite der Bank, gehoert der Engine (Audio Thread).
#[derive(Debug)]
pub(crate) struct MeterWriter {
    bank: Arc<Bank>,
    /// Geglaetteter Mittelwert der Quadrate je Platz und Kanal, im Konstruktor angelegt.
    mean_sq: Box<[[f32; 2]]>,
    /// Kehrwert der Zeitkonstante in Frames.
    inv_tau_frames: f32,
}

impl MeterWriter {
    /// Legt die Bank fuer `tracks` Spuren und den Master an, ausserhalb des Audio Threads.
    #[cfg(test)]
    pub(crate) fn new(tracks: usize, sample_rate: f32) -> Self {
        Self::with_plan_tracks(tracks, 0, sample_rate)
    }

    /// Legt die Bank fuer `tracks` Spuren, `plan_tracks` Plan Spuren und den Master an,
    /// ausserhalb des Audio Threads.
    pub(crate) fn with_plan_tracks(tracks: usize, plan_tracks: usize, sample_rate: f32) -> Self {
        let len = tracks + plan_tracks + 1;
        let slots = (0..len).map(|_| Slot::default()).collect();
        let tau_frames = RMS_TIME_MS * 0.001 * sample_rate;
        Self {
            bank: Arc::new(Bank {
                slots,
                tracks,
                plan_tracks,
            }),
            mean_sq: vec![[0.0; 2]; len].into_boxed_slice(),
            inv_tau_frames: if tau_frames > 0.0 {
                1.0 / tau_frames
            } else {
                1.0
            },
        }
    }

    /// Ein neuer Leser auf dieselbe Bank.
    pub(crate) fn reader(&self) -> MeterReader {
        MeterReader {
            bank: Arc::clone(&self.bank),
        }
    }

    /// Platz des Masters.
    pub(crate) fn master(&self) -> usize {
        self.mean_sq.len().saturating_sub(1)
    }

    /// Schreibt die Werte eines Stuecks in den Platz der Plan Spur `track`, wie [`Self::commit`].
    /// Eine Plan Spur ohne Meter wird ignoriert.
    ///
    /// Liefert, ob der Platz danach noch Pegel hat (geglaetteter RMS oder Spitze nicht 0). Ohne
    /// Pegel und ohne neues Signal aendert ein weiterer Aufruf mit Stille nichts mehr.
    pub(crate) fn commit_plan(&mut self, track: usize, stats: &ChunkStats, frames: usize) -> bool {
        if track < self.bank.plan_tracks {
            self.commit(self.bank.tracks + track, stats, frames);
            let live = |v: &[f32; 2]| v.iter().any(|&x| x != 0.0);
            return live(&stats.peak)
                || self
                    .mean_sq
                    .get(self.bank.tracks + track)
                    .is_some_and(|ms| live(ms));
        }
        false
    }

    /// Schreibt die Werte eines Stuecks von `frames` Frames in den Platz `slot`.
    /// Ohne Allokation, Sperre oder Panic, ein unbekannter Platz wird ignoriert.
    pub(crate) fn commit(&mut self, slot: usize, stats: &ChunkStats, frames: usize) {
        let (Some(out), Some(mean_sq)) = (self.bank.slots.get(slot), self.mean_sq.get_mut(slot))
        else {
            return;
        };
        if frames == 0 {
            return;
        }
        // Anteil, mit dem das Stueck eingeht: 1 - exp(-n / tau), ueber `exp_m1` genau auch
        // fuer einzelne Frames.
        let coef = -(-(frames as f32) * self.inv_tau_frames).exp_m1();
        let inv_n = 1.0 / frames as f32;
        for (((ms, &sum), &peak), (rms_out, peak_out)) in mean_sq
            .iter_mut()
            .zip(stats.sum_sq.iter())
            .zip(stats.peak.iter())
            .zip(out.rms.iter().zip(out.peak.iter()))
        {
            // Riesige Werte koennen die Summe unendlich machen, die Anzeige bleibt endlich.
            let mean = (sum * inv_n).min(f32::MAX);
            *ms = flush_denormal(*ms + (mean - *ms) * coef);
            if !ms.is_finite() {
                *ms = f32::MAX;
            }
            rms_out.store(ms.sqrt().to_bits(), Ordering::Relaxed);
            // Spitzen sind endlich und nie negativ, ihre Bits ordnen sich wie die Zahlen.
            peak_out.fetch_max(peak.to_bits(), Ordering::Relaxed);
            if peak >= CLIP_LEVEL {
                out.clip.store(true, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Schreibt `frames` Frames aus `f` in Stuecken von `chunk` Frames.
    fn feed(
        w: &mut MeterWriter,
        slot: usize,
        frames: usize,
        chunk: usize,
        f: impl Fn(usize) -> (f32, f32),
    ) {
        let mut start = 0;
        while start < frames {
            let n = chunk.min(frames - start);
            let mut stats = ChunkStats::default();
            for i in start..start + n {
                let (l, r) = f(i);
                stats.add(l, r);
            }
            w.commit(slot, &stats, n);
            start += n;
        }
    }

    fn sine(amp: f32) -> impl Fn(usize) -> (f32, f32) {
        move |i| {
            let v = (std::f32::consts::TAU * 440.0 * i as f32 / SR).sin() * amp;
            (v, v * 0.5)
        }
    }

    #[test]
    fn new_bank_reads_silence_and_knows_its_tracks() {
        let w = MeterWriter::new(3, SR);
        let r = w.reader();
        assert_eq!(r.track_count(), 3);
        assert_eq!(w.master(), 3);
        for t in 0..3 {
            assert_eq!(r.track(t), Some(MeterReading::default()));
        }
        assert_eq!(r.master(), MeterReading::default());
        let empty = MeterWriter::new(0, SR).reader();
        assert_eq!(empty.track_count(), 0);
        assert_eq!(empty.take_master(), MeterReading::default());
    }

    #[test]
    fn unknown_track_reads_none() {
        let r = MeterWriter::new(2, SR).reader();
        // Platz 2 ist der Master, keine Spur.
        assert_eq!(r.track(2), None);
        assert_eq!(r.take_track(2), None);
        assert_eq!(r.track(usize::MAX), None);
    }

    #[test]
    fn reader_is_cloneable_and_shareable() {
        fn assert_shared<T: Clone + Send + Sync + 'static>() {}
        assert_shared::<MeterReader>();
    }

    #[test]
    fn peak_holds_until_take_and_peek_keeps_it() {
        let mut w = MeterWriter::new(1, SR);
        let r = w.reader();
        feed(&mut w, 0, 64, 64, |i| {
            if i == 10 { (0.7, -0.4) } else { (0.1, 0.1) }
        });
        // Ein leiseres Stueck danach senkt die gehaltene Spitze nicht.
        feed(&mut w, 0, 64, 64, |_| (0.2, 0.2));
        let peek = r.track(0).unwrap();
        assert_eq!((peek.peak_l, peek.peak_r), (0.7, 0.4));
        assert_eq!(r.track(0).unwrap().peak_l, 0.7, "peek setzt nicht zurueck");
        let took = r.take_track(0).unwrap();
        assert_eq!((took.peak_l, took.peak_r), (0.7, 0.4));
        let after = r.track(0).unwrap();
        assert_eq!((after.peak_l, after.peak_r), (0.0, 0.0));
        assert!(after.rms_l > 0.0, "take laesst den Effektivwert stehen");
        // Der Master ist ein eigener Platz.
        assert_eq!(r.master().peak_l, 0.0);
        feed(&mut w, 1, 16, 16, |_| (0.3, 0.6));
        let m = r.take_master();
        assert_eq!((m.peak_l, m.peak_r), (0.3, 0.6));
    }

    #[test]
    fn rms_of_a_steady_sine_settles_and_falls_back() {
        let mut w = MeterWriter::new(1, SR);
        let r = w.reader();
        // Fuenf Zeitkonstanten: der Mittelwert der Quadrate liegt dann auf 99,3 Prozent.
        let frames = (5.0 * RMS_TIME_MS * 0.001 * SR) as usize;
        feed(&mut w, 0, frames, 256, sine(0.8));
        let m = r.track(0).unwrap();
        let want = 0.8 / 2f32.sqrt();
        assert!(
            (m.rms_l / want - 1.0).abs() < 0.01,
            "{} statt {want}",
            m.rms_l
        );
        assert!((m.rms_r / (want * 0.5) - 1.0).abs() < 0.01, "{}", m.rms_r);
        // Nach einer Zeitkonstante Stille ist der Mittelwert auf 1/e gefallen.
        let tau = (RMS_TIME_MS * 0.001 * SR) as usize;
        feed(&mut w, 0, tau, 256, |_| (0.0, 0.0));
        let fallen = r.track(0).unwrap().rms_l;
        let want = m.rms_l * (-0.5f32).exp();
        assert!((fallen / want - 1.0).abs() < 0.02, "{fallen} statt {want}");
    }

    #[test]
    fn rms_time_constant_does_not_depend_on_chunk_size() {
        let frames = 20_000;
        let rms = |chunk| {
            let mut w = MeterWriter::new(1, SR);
            feed(&mut w, 0, frames, chunk, sine(0.5));
            w.reader().track(0).unwrap().rms_l
        };
        let base = rms(256);
        assert!(base > 0.1, "{base}");
        for chunk in [1, 37, 64, 200] {
            let got = rms(chunk);
            assert!(
                (got / base - 1.0).abs() < 0.01,
                "Stueck {chunk}: {got} statt {base}"
            );
        }
    }

    #[test]
    fn clip_flag_at_full_scale_only() {
        let mut w = MeterWriter::new(1, SR);
        let r = w.reader();
        feed(&mut w, 0, 32, 32, |_| (0.999, -0.999));
        assert!(!r.track(0).unwrap().clipped);
        feed(&mut w, 0, 32, 32, |i| {
            if i == 5 { (0.0, -1.0) } else { (0.0, 0.0) }
        });
        assert!(r.track(0).unwrap().clipped, "peek laesst Clip stehen");
        assert!(r.take_track(0).unwrap().clipped);
        assert!(!r.track(0).unwrap().clipped, "take setzt Clip zurueck");
    }

    #[test]
    fn non_finite_samples_read_as_silence() {
        let mut w = MeterWriter::new(1, SR);
        let r = w.reader();
        let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.5];
        feed(&mut w, 0, 4, 4, |i| (bad[i], bad[3 - i]));
        let m = r.take_track(0).unwrap();
        assert_eq!((m.peak_l, m.peak_r), (0.5, 0.5));
        assert!(m.rms_l.is_finite() && m.rms_l > 0.0);
        assert!(!m.clipped);
        // Riesige endliche Werte machen den Effektivwert nicht unendlich.
        feed(&mut w, 0, 256, 256, |_| (f32::MAX, -f32::MAX));
        let m = r.track(0).unwrap();
        assert!(m.rms_l.is_finite() && m.rms_r.is_finite(), "{m:?}");
        assert!(m.clipped);
    }

    #[test]
    fn unknown_slot_is_ignored() {
        let mut w = MeterWriter::new(1, SR);
        let r = w.reader();
        feed(&mut w, 7, 16, 16, |_| (0.9, 0.9));
        assert_eq!(r.track(0), Some(MeterReading::default()));
        assert_eq!(r.master(), MeterReading::default());
    }
}
