//! Lookahead Peak Limiter mit weicher Pegelabsenkung.
//!
//! Verfahren: Aus dem Spitzenpegel jedes Samples folgt die noetige
//! Verstaerkung. Ein gleitendes Minimum ueber das Lookahead Fenster, eine
//! Rueckstell Huellkurve und ein gleitender Mittelwert gleicher Laenge ergeben
//! eine weiche Verstaerkung, die zu dem Zeitpunkt, an dem eine Spitze am
//! Ausgang erscheint, garantiert nicht ueber dem noetigen Wert liegt. Ein
//! letztes Begrenzen auf die Decke faengt Rundungsfehler ab.
//!
//! Das Minimum reicht zusaetzlich 10 ms zurueck. So faellt die Absenkung zwischen den Halbwellen
//! eines Basstons ab 50 Hz nicht zurueck und verzerrt ihn nicht. Das leistet sonst nur eine lange
//! Vorausschau, das Halten kostet dagegen keine Latenz.
//!
//! Alle Puffer entstehen im Konstruktor fuer die maximale Abtastrate.

use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, coef};

/// So lange bleibt eine Absenkung mindestens stehen, eine halbe Periode von 50 Hz.
const HOLD_MS: f32 = 10.0;

/// Zeitkonstante, mit der eine neue Decke gleitet, in Sekunden.
const CEILING_SECS: f32 = 0.01;

fn hold_len(sr: f32) -> usize {
    (HOLD_MS * sr / 1000.0).ceil() as usize
}

fn clean(x: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if x.is_nan() { default } else { x.clamp(lo, hi) }
}

/// Stereo Limiter, dessen Ausgang die Decke nie ueberschreitet.
pub struct Limiter {
    // Verzoegerte Audio Daten
    audio_l: Vec<f32>,
    audio_r: Vec<f32>,
    write: usize,
    // Gleitendes Minimum als Deque ueber (Position, Wert)
    dq_val: Vec<f32>,
    dq_pos: Vec<u64>,
    dq_head: usize,
    dq_len: usize,
    counter: u64,
    // Gleitender Mittelwert
    avg_ring: Vec<f32>,
    avg_idx: usize,
    avg_sum: f64,
    // Rueckstell Huellkurve
    held: f32,
    gain: f32,
    // Einstellungen
    sample_rate: f32,
    max_sample_rate: f32,
    lookahead_ms: f32,
    /// Verzoegerung in Samples, zugleich Latenz.
    delay: usize,
    /// Um so viel reicht das Minimum weiter zurueck als der Mittelwert.
    hold: usize,
    /// Decke in dB und als Faktor je Sample, um die Latenz versetzt.
    ceiling_db: Smoothed,
    ceiling: f32,
    ceilings: Vec<f32>,
    ceiling_coef: f32,
    /// Vor dem ersten Sample gilt eine neue Decke sofort.
    primed: bool,
    release_ms: f32,
    release_coef: f32,
}

impl Limiter {
    /// Legt den Vorausschau Puffer fuer Abtastraten bis `max_sample_rate` an.
    pub fn new(sample_rate: f32, max_sample_rate: f32, lookahead_ms: f32) -> Self {
        let max_sample_rate = clean(max_sample_rate, 48_000.0, 8_000.0, 768_000.0);
        let lookahead_ms = clean(lookahead_ms, 5.0, 0.0, 50.0);
        let max_delay = (lookahead_ms * max_sample_rate / 1000.0).ceil() as usize;
        let candidates = max_delay + hold_len(max_sample_rate) + 2;
        let mut l = Self {
            audio_l: prefaulted_line(max_delay + 1),
            audio_r: prefaulted_line(max_delay + 1),
            write: 0,
            dq_val: vec![1.0; candidates],
            dq_pos: prefaulted_line(candidates),
            dq_head: 0,
            dq_len: 0,
            counter: 0,
            avg_ring: vec![1.0; max_delay + 1],
            avg_idx: 0,
            avg_sum: 0.0,
            held: 1.0,
            gain: 1.0,
            sample_rate: 48_000.0,
            max_sample_rate,
            lookahead_ms,
            delay: 0,
            hold: 0,
            ceiling_db: Smoothed::new(0.0),
            ceiling: 1.0,
            ceilings: vec![1.0; max_delay + 1],
            ceiling_coef: 1.0,
            primed: false,
            release_ms: 100.0,
            release_coef: 0.0,
        };
        l.set_sample_rate(sample_rate);
        l
    }

    /// Obergrenze in dBFS.
    pub fn set_ceiling_db(&mut self, db: f32) {
        let db = clean(db, 0.0, -60.0, 0.0);
        self.ceiling_db.set(db, -60.0, 0.0, !self.primed);
        if !self.primed {
            self.start_ceiling();
        }
    }

    fn start_ceiling(&mut self) {
        self.ceiling_db.snap();
        self.ceiling = 10f32.powf(self.ceiling_db.get() / 20.0);
        self.ceilings.fill(self.ceiling);
    }

    /// Rueckstellzeit in Millisekunden.
    pub fn set_release_ms(&mut self, ms: f32) {
        self.release_ms = clean(ms, self.release_ms, 1.0, 2000.0);
        self.update_release();
    }

    /// Latenz in Samples, um die der Ausgang verspaetet ist.
    pub fn latency_samples(&self) -> usize {
        self.delay
    }

    /// Aktuelle Pegelabsenkung in dB als positive Zahl, fuer die Anzeige.
    pub fn gain_reduction_db(&self) -> f32 {
        if self.gain >= 1.0 {
            0.0
        } else {
            -20.0 * self.gain.max(1e-6).log10()
        }
    }

    fn update_release(&mut self) {
        self.release_coef = 1.0 - (-1.0 / (self.release_ms * 0.001 * self.sample_rate)).exp();
    }

    /// Fensterlaenge des Mittelwerts.
    fn window(&self) -> usize {
        self.delay + 1
    }
}

impl Effect for Limiter {
    fn reset(&mut self) {
        self.audio_l.fill(0.0);
        self.audio_r.fill(0.0);
        self.write = 0;
        self.dq_head = 0;
        self.dq_len = 0;
        self.counter = 0;
        self.avg_ring.fill(1.0);
        self.avg_idx = 0;
        self.avg_sum = self.window() as f64;
        self.held = 1.0;
        self.gain = 1.0;
        self.primed = false;
        self.start_ceiling();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = clean(sr, 48_000.0, 8_000.0, self.max_sample_rate);
        let max_delay = self.audio_l.len() - 1;
        self.delay =
            ((self.lookahead_ms * self.sample_rate / 1000.0).round() as usize).min(max_delay);
        self.hold = hold_len(self.sample_rate);
        self.ceiling_coef = coef(CEILING_SECS, self.sample_rate);
        self.update_release();
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let window = self.window();
        let reach = (window + self.hold) as u64;
        let audio_cap = self.audio_l.len();
        let dq_cap = self.dq_val.len();

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_l = sanitize(*l);
            let in_r = sanitize(*r);

            let before = self.ceiling_db.get();
            let db = self.ceiling_db.next(self.ceiling_coef);
            if db != before {
                self.ceiling = 10f32.powf(db / 20.0);
            }
            let ceiling = self.ceiling;

            // Noetige Verstaerkung fuer dieses Sample
            let peak = in_l.abs().max(in_r.abs());
            let need = if peak > ceiling {
                (ceiling / peak).max(1e-6)
            } else {
                1.0
            };

            // Gleitendes Minimum ueber das Fenster
            while self.dq_len > 0 {
                let back = (self.dq_head + self.dq_len - 1) % dq_cap;
                if self.dq_val.get(back).copied().unwrap_or(1.0) >= need {
                    self.dq_len -= 1;
                } else {
                    break;
                }
            }
            let tail = (self.dq_head + self.dq_len) % dq_cap;
            if let (Some(v), Some(p)) = (self.dq_val.get_mut(tail), self.dq_pos.get_mut(tail)) {
                *v = need;
                *p = self.counter;
            }
            self.dq_len += 1;
            while self.dq_len > 1 {
                let front = self.dq_pos.get(self.dq_head).copied().unwrap_or(0);
                if front + reach <= self.counter {
                    self.dq_head = (self.dq_head + 1) % dq_cap;
                    self.dq_len -= 1;
                } else {
                    break;
                }
            }
            let min = self.dq_val.get(self.dq_head).copied().unwrap_or(1.0);
            self.counter = self.counter.wrapping_add(1);

            // Rueckstellung: Absenkung faellt nur langsam zurueck
            let relaxed = self.held + (1.0 - self.held) * self.release_coef;
            self.held = min.min(relaxed);

            // Gleitender Mittelwert macht den Verlauf weich
            let old = self.avg_ring.get(self.avg_idx).copied().unwrap_or(1.0);
            if let Some(slot) = self.avg_ring.get_mut(self.avg_idx) {
                *slot = self.held;
            }
            self.avg_sum += f64::from(self.held) - f64::from(old);
            self.avg_idx += 1;
            if self.avg_idx >= window {
                self.avg_idx = 0;
            }
            self.gain = ((self.avg_sum / window as f64) as f32).clamp(0.0, 1.0);

            // Audio um die Latenz verzoegern und Verstaerkung anwenden
            if let Some(slot) = self.audio_l.get_mut(self.write) {
                *slot = in_l;
            }
            if let Some(slot) = self.audio_r.get_mut(self.write) {
                *slot = in_r;
            }
            if let Some(slot) = self.ceilings.get_mut(self.write) {
                *slot = ceiling;
            }
            let read = (self.write + audio_cap - self.delay) % audio_cap;
            let out_l = self.audio_l.get(read).copied().unwrap_or(0.0) * self.gain;
            let out_r = self.audio_r.get(read).copied().unwrap_or(0.0) * self.gain;
            // Die Decke, fuer die diese Verstaerkung gerechnet wurde.
            let ceiling = self.ceilings.get(read).copied().unwrap_or(ceiling);
            self.write = (self.write + 1) % audio_cap;

            *l = out_l.clamp(-ceiling, ceiling);
            *r = out_r.clamp(-ceiling, ceiling);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn db(x: f32) -> f32 {
        10f32.powf(x / 20.0)
    }

    fn sine(amp: f32, len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| amp * (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / SR).sin())
            .collect()
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn never_exceeds_ceiling_on_loud_sine() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(-1.0);
        let mut l = sine(2.0, 20_000);
        let mut r = sine(-3.0, 20_000);
        lim.process(&mut l, &mut r);
        let ceiling = db(-1.0);
        assert!(peak(&l) <= ceiling, "links {}", peak(&l));
        assert!(peak(&r) <= ceiling, "rechts {}", peak(&r));
        assert!(peak(&r) > ceiling * 0.9, "limitiert zu stark");
    }

    #[test]
    fn never_exceeds_ceiling_on_impulses() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(-6.0);
        let mut l = vec![0.0; 5000];
        let mut r = vec![0.0; 5000];
        for (i, x) in [0usize, 1, 2, 300, 301, 1000, 4999].iter().enumerate() {
            l[*x] = 8.0 - i as f32;
            r[*x] = -8.0;
        }
        lim.process(&mut l, &mut r);
        let ceiling = db(-6.0);
        assert!(peak(&l) <= ceiling && peak(&r) <= ceiling);
    }

    #[test]
    fn gain_reduction_is_smooth_and_reported() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(0.0);
        let src = sine(2.0, 12_000);
        let mut l = src.clone();
        let mut r = src;
        let mut max_gr = 0.0f32;
        for i in 0..l.len() {
            lim.process(&mut l[i..=i], &mut r[i..=i]);
            max_gr = max_gr.max(lim.gain_reduction_db());
        }
        // Amplitude 2 auf Decke 1 braucht rund 6 dB
        assert!((5.9..6.3).contains(&max_gr), "Reduktion {max_gr}");
        // Keine Spruenge im Ausgang: Anstieg pro Sample bleibt klein
        let step = l
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        assert!(step < 0.2, "Sprung {step}");
    }

    #[test]
    fn quiet_signal_passes_unchanged_after_latency() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(-1.0);
        let src = sine(0.1, 3000);
        let mut l = src.clone();
        let mut r = src.clone();
        lim.process(&mut l, &mut r);
        let lat = lim.latency_samples();
        for i in lat..src.len() {
            assert!((l[i] - src[i - lat]).abs() < 1e-5, "Abweichung bei {i}");
            assert!((r[i] - src[i - lat]).abs() < 1e-5);
        }
        assert_eq!(lim.gain_reduction_db(), 0.0);
    }

    #[test]
    fn reports_latency_of_lookahead() {
        let lim = Limiter::new(SR, SR, 5.0);
        assert_eq!(lim.latency_samples(), 240);
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(0.0);
        let mut l = vec![0.0; 1000];
        l[0] = 0.5;
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        assert!((l[240] - 0.5).abs() < 1e-6);
        assert_eq!(l.iter().filter(|x| x.abs() > 1e-6).count(), 1);
    }

    #[test]
    fn a_short_lookahead_keeps_bass_clean() {
        // 6 dB ueber der Decke. Ohne Halten laegen die Obertoene bei -32 dB (0,5 ms) und selbst
        // mit 2 ms Vorausschau bei -36 dB.
        for freq in [50.0, 100.0, 300.0] {
            let mut lim = Limiter::new(SR, SR, 0.5);
            lim.set_ceiling_db(-0.3);
            let mut l: Vec<f32> = crate::testutil::sine(freq, 48_000);
            l.iter_mut().for_each(|v| *v *= 2.0);
            let mut r = l.clone();
            lim.process(&mut l, &mut r);
            let level = |n: f32| crate::testutil::power_at(&l[24_000..], freq * n);
            let rest: f32 = (2..20).map(|n| level(n as f32)).sum();
            let db = 10.0 * (rest / level(1.0)).log10();
            assert!(db < -80.0, "{freq}: {db}");
        }
    }

    #[test]
    fn gain_recovers_after_release() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(-1.0);
        lim.set_release_ms(50.0);
        let mut l = sine(3.0, 2000);
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        assert!(lim.gain_reduction_db() > 3.0);
        let mut l = vec![0.0; 24_000];
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        assert!(lim.gain_reduction_db() < 0.1);
    }

    #[test]
    fn reset_clears_state() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        let mut l = sine(4.0, 1000);
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        lim.reset();
        assert_eq!(lim.gain_reduction_db(), 0.0);
        let mut l = vec![0.0; 1000];
        let mut r = l.clone();
        lim.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }

    #[test]
    fn invalid_input_stays_finite_and_below_ceiling() {
        let mut lim = Limiter::new(SR, SR, 5.0);
        lim.set_ceiling_db(f32::NAN);
        lim.set_release_ms(f32::NAN);
        let mut l = vec![f32::NAN; 500];
        let mut r = vec![f32::INFINITY; 400];
        l[100] = 1.0e30;
        lim.process(&mut l, &mut r);
        assert!(
            l[..400]
                .iter()
                .chain(&r)
                .all(|x| x.is_finite() && x.abs() <= 1.0)
        );
        lim.set_sample_rate(1.0e9);
        lim.set_sample_rate(f32::NAN);
    }
}
