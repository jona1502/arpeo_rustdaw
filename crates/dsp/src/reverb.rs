//! Algorithmischer Stereo Hall nach Freeverb: parallele Kammfilter mit
//! Daempfung, dahinter Allpaesse in Reihe, rechts leicht verstimmt fuer die
//! Stereobreite.
//!
//! Alle Puffer entstehen im Konstruktor fuer die maximale Abtastrate. Die
//! genutzte Laenge skaliert mit der aktuellen Abtastrate.
//!
//! Mischung und Breite gleiten (Einpol, 5 ms), vor dem ersten Block springen sie direkt.
//! Raumgroesse und Daempfung wirken nur in der Rueckkopplung der Kammfilter, ein Sprung dort
//! erscheint nicht am Ausgang, sie gelten sofort. Die Vorverzoegerung blendet in 30 ms zwischen
//! alter und neuer Leseposition.

use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, Smoothed, coef, ramp_len};

/// Laengen der Kammfilter in Samples bei 44,1 kHz.
const COMB_TUNING: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
/// Laengen der Allpaesse in Samples bei 44,1 kHz.
const ALLPASS_TUNING: [usize; 4] = [556, 441, 341, 225];
/// Versatz des rechten Kanals in Samples bei 44,1 kHz.
const STEREO_SPREAD: usize = 23;
/// Eingangspegel, haelt die Summe der Kammfilter im Rahmen.
const INPUT_GAIN: f32 = 0.015;
/// Ausgleich fuer den kleinen Eingangspegel.
const WET_SCALE: f32 = 3.0;
/// Rueckkopplung der Allpaesse.
const ALLPASS_FEEDBACK: f32 = 0.5;
/// Groesste Vorverzoegerung in Millisekunden.
const MAX_PREDELAY_MS: f32 = 200.0;
/// Zeitkonstante der Glaettung von Mischung und Breite in Sekunden.
const SMOOTH_SECONDS: f32 = 0.005;
/// Dauer der Blende beim Wechsel der Vorverzoegerung.
const PREDELAY_FADE_SECONDS: f32 = 0.03;
/// Bezugsabtastrate der Tabellen.
const BASE_RATE: f32 = 44_100.0;

fn clean(x: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if x.is_nan() { default } else { x.clamp(lo, hi) }
}

/// Laenge bei Bezugsrate auf `rate` umrechnen und in den Puffer begrenzen.
fn scaled(tuning: usize, rate: f32, cap: usize) -> usize {
    ((tuning as f32 * rate / BASE_RATE).round() as usize).clamp(1, cap.max(1))
}

/// Kammfilter mit Tiefpass in der Rueckkopplung.
struct Comb {
    buf: Vec<f32>,
    len: usize,
    idx: usize,
    store: f32,
}

impl Comb {
    fn new(tuning: usize, max_rate: f32) -> Self {
        let cap = (tuning as f32 * max_rate / BASE_RATE).ceil() as usize + 1;
        Self {
            buf: prefaulted_line(cap),
            len: cap,
            idx: 0,
            store: 0.0,
        }
    }

    fn resize(&mut self, tuning: usize, rate: f32) {
        self.len = scaled(tuning, rate, self.buf.len());
        self.clear();
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.store = 0.0;
    }

    fn tick(&mut self, input: f32, feedback: f32, damp: f32) -> f32 {
        let out = self.buf.get(self.idx).copied().unwrap_or(0.0);
        self.store = sanitize(out * (1.0 - damp) + self.store * damp);
        if let Some(slot) = self.buf.get_mut(self.idx) {
            *slot = sanitize(input + self.store * feedback);
        }
        self.idx += 1;
        if self.idx >= self.len {
            self.idx = 0;
        }
        out
    }
}

/// Allpass zur Verdichtung der Echos.
struct Allpass {
    buf: Vec<f32>,
    len: usize,
    idx: usize,
}

impl Allpass {
    fn new(tuning: usize, max_rate: f32) -> Self {
        let cap = (tuning as f32 * max_rate / BASE_RATE).ceil() as usize + 1;
        Self {
            buf: prefaulted_line(cap),
            len: cap,
            idx: 0,
        }
    }

    fn resize(&mut self, tuning: usize, rate: f32) {
        self.len = scaled(tuning, rate, self.buf.len());
        self.clear();
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }

    fn tick(&mut self, input: f32) -> f32 {
        let held = self.buf.get(self.idx).copied().unwrap_or(0.0);
        if let Some(slot) = self.buf.get_mut(self.idx) {
            *slot = sanitize(input + held * ALLPASS_FEEDBACK);
        }
        self.idx += 1;
        if self.idx >= self.len {
            self.idx = 0;
        }
        sanitize(held - input)
    }
}

/// Stereo Hall.
pub struct Reverb {
    combs_l: Vec<Comb>,
    combs_r: Vec<Comb>,
    allpass_l: Vec<Allpass>,
    allpass_r: Vec<Allpass>,
    predelay: Vec<f32>,
    predelay_write: usize,
    /// Vorverzoegerung in Samples: vor und nach dem laufenden Wechsel.
    taps: [usize; 2],
    /// Anteil der neuen Leseposition, 1 ausserhalb eines Wechsels.
    fade: Ramp,
    sample_rate: f32,
    max_sample_rate: f32,
    room: f32,
    damping: f32,
    width: Smoothed,
    mix: Smoothed,
    smooth_coef: f32,
    /// Vor dem ersten Block springen Mischung und Breite direkt.
    primed: bool,
    predelay_ms: f32,
}

impl Reverb {
    /// Legt alle Puffer fuer Abtastraten bis `max_sample_rate` an.
    pub fn new(sample_rate: f32, max_sample_rate: f32) -> Self {
        let max = clean(max_sample_rate, 48_000.0, 8_000.0, 768_000.0);
        let predelay_cap = (MAX_PREDELAY_MS * max / 1000.0).ceil() as usize + 1;
        let mut r = Self {
            combs_l: COMB_TUNING.iter().map(|&t| Comb::new(t, max)).collect(),
            combs_r: COMB_TUNING
                .iter()
                .map(|&t| Comb::new(t + STEREO_SPREAD, max))
                .collect(),
            allpass_l: ALLPASS_TUNING
                .iter()
                .map(|&t| Allpass::new(t, max))
                .collect(),
            allpass_r: ALLPASS_TUNING
                .iter()
                .map(|&t| Allpass::new(t + STEREO_SPREAD, max))
                .collect(),
            predelay: prefaulted_line(predelay_cap),
            predelay_write: 0,
            taps: [0; 2],
            fade: Ramp::new(1.0, 1),
            sample_rate: 48_000.0,
            max_sample_rate: max,
            room: 0.5,
            damping: 0.5,
            width: Smoothed::new(1.0),
            mix: Smoothed::new(0.3),
            smooth_coef: 1.0,
            primed: false,
            predelay_ms: 0.0,
        };
        r.set_sample_rate(sample_rate);
        r
    }

    /// Raumgroesse, 0 bis 1.
    pub fn set_room_size(&mut self, room: f32) {
        self.room = clean(room, self.room, 0.0, 1.0);
    }

    /// Daempfung hoher Frequenzen in der Fahne, 0 bis 1.
    pub fn set_damping(&mut self, damping: f32) {
        self.damping = clean(damping, self.damping, 0.0, 1.0);
    }

    /// Stereobreite, 0 mono bis 1 voll.
    pub fn set_width(&mut self, width: f32) {
        self.width.set(width, 0.0, 1.0, !self.primed);
    }

    /// Mischung, 0 trocken bis 1 nur Hall.
    pub fn set_mix(&mut self, mix: f32) {
        self.mix.set(mix, 0.0, 1.0, !self.primed);
    }

    /// Vorverzoegerung in Millisekunden, bis 200. Im Betrieb blendet der Hall von der alten zur
    /// neuen Leseposition, Aenderungen waehrend der Blende folgen danach.
    pub fn set_predelay_ms(&mut self, ms: f32) {
        self.predelay_ms = clean(ms, self.predelay_ms, 0.0, MAX_PREDELAY_MS);
        if !self.primed {
            self.snap_predelay();
        }
    }

    fn wanted_tap(&self) -> usize {
        let samples = (self.predelay_ms * self.sample_rate / 1000.0).round() as usize;
        samples.min(self.predelay.len().saturating_sub(1))
    }

    fn snap_predelay(&mut self) {
        self.taps = [self.wanted_tap(); 2];
        self.fade.set_target(1.0);
        self.fade.snap();
    }

    /// Eingang der Kaemme, `tap` Samples vor der Schreibposition.
    fn delayed(&self, tap: usize) -> f32 {
        let cap = self.predelay.len();
        let read = (self.predelay_write + cap - tap) % cap.max(1);
        self.predelay.get(read).copied().unwrap_or(0.0)
    }
}

impl Effect for Reverb {
    fn reset(&mut self) {
        for c in self.combs_l.iter_mut().chain(self.combs_r.iter_mut()) {
            c.clear();
        }
        for a in self.allpass_l.iter_mut().chain(self.allpass_r.iter_mut()) {
            a.clear();
        }
        self.predelay.fill(0.0);
        self.predelay_write = 0;
        self.primed = false;
        self.width.snap();
        self.mix.snap();
        self.snap_predelay();
    }

    /// Stellt die Laengen um und loescht dabei die Fahne.
    fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = clean(sr, 48_000.0, 8_000.0, self.max_sample_rate);
        let rate = self.sample_rate;
        for (c, &t) in self.combs_l.iter_mut().zip(&COMB_TUNING) {
            c.resize(t, rate);
        }
        for (c, &t) in self.combs_r.iter_mut().zip(&COMB_TUNING) {
            c.resize(t + STEREO_SPREAD, rate);
        }
        for (a, &t) in self.allpass_l.iter_mut().zip(&ALLPASS_TUNING) {
            a.resize(t, rate);
        }
        for (a, &t) in self.allpass_r.iter_mut().zip(&ALLPASS_TUNING) {
            a.resize(t + STEREO_SPREAD, rate);
        }
        self.fade = Ramp::new(1.0, ramp_len(PREDELAY_FADE_SECONDS, rate));
        self.smooth_coef = coef(SMOOTH_SECONDS, rate);
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let feedback = 0.7 + 0.28 * self.room;
        let damp = self.damping * 0.4;
        let k = self.smooth_coef;
        self.primed = true;
        let cap = self.predelay.len();
        let wanted = self.wanted_tap();

        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_l = sanitize(*l);
            let in_r = sanitize(*r);

            // Vorverzoegerung auf dem Mono Eingang
            let mono = (in_l + in_r) * INPUT_GAIN;
            if let Some(slot) = self.predelay.get_mut(self.predelay_write) {
                *slot = mono;
            }
            if self.fade.is_settled() && wanted != self.taps[1] {
                self.taps = [self.taps[1], wanted];
                self.fade.set_target(0.0);
                self.fade.snap();
                self.fade.set_target(1.0);
            }
            let mut input = self.delayed(self.taps[1]);
            if !self.fade.is_settled() {
                let g = self.fade.tick();
                let old = self.delayed(self.taps[0]);
                input = old + (input - old) * g * g * (3.0 - 2.0 * g);
            }
            self.predelay_write = (self.predelay_write + 1) % cap.max(1);

            let mut sum_l = 0.0;
            for c in self.combs_l.iter_mut() {
                sum_l += c.tick(input, feedback, damp);
            }
            let mut sum_r = 0.0;
            for c in self.combs_r.iter_mut() {
                sum_r += c.tick(input, feedback, damp);
            }
            for a in self.allpass_l.iter_mut() {
                sum_l = a.tick(sum_l);
            }
            for a in self.allpass_r.iter_mut() {
                sum_r = a.tick(sum_r);
            }

            let width = self.width.next(k);
            let mix = self.mix.next(k);
            let wet1 = WET_SCALE * (width * 0.5 + 0.5);
            let wet2 = WET_SCALE * (1.0 - width) * 0.5;
            let wet_l = sum_l * wet1 + sum_r * wet2;
            let wet_r = sum_r * wet1 + sum_l * wet2;
            *l = sanitize(in_l * (1.0 - mix) + wet_l * mix);
            *r = sanitize(in_r * (1.0 - mix) + wet_r * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{max_step, run_with_change, sine, turn_click};

    use crate::testutil::SR;

    fn wet_reverb() -> Reverb {
        let mut r = Reverb::new(SR, SR);
        r.set_mix(1.0);
        r.set_predelay_ms(0.0);
        r
    }

    fn run_impulse(r: &mut Reverb, len: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; len];
        l[0] = 1.0;
        let mut rr = l.clone();
        r.process(&mut l, &mut rr);
        (l, rr)
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
    }

    #[test]
    fn tail_exists_decays_and_is_finite() {
        let mut r = wet_reverb();
        r.set_room_size(0.5);
        let (l, rr) = run_impulse(&mut r, 96_000 * 2);
        assert!(l.iter().chain(&rr).all(|x| x.is_finite()));
        let early = peak(&l[..24_000]);
        let late = peak(&l[l.len() - 12_000..]);
        assert!(early > 0.001, "keine Fahne: {early}");
        assert!(late < early * 0.01, "klingt nicht ab: {late} gegen {early}");
    }

    #[test]
    fn bigger_room_rings_longer() {
        let late = |room: f32| {
            let mut r = wet_reverb();
            r.set_room_size(room);
            let (l, _) = run_impulse(&mut r, 48_000);
            peak(&l[36_000..])
        };
        assert!(late(0.9) > late(0.3));
    }

    #[test]
    fn mix_zero_is_dry() {
        let mut r = Reverb::new(SR, SR);
        r.set_mix(0.0);
        let src: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.07).sin() * 0.6).collect();
        let (mut l, mut rr) = (src.clone(), src.clone());
        r.process(&mut l, &mut rr);
        assert_eq!(l, src);
        assert_eq!(rr, src);
    }

    #[test]
    fn width_controls_stereo_difference() {
        let diff = |width: f32| {
            let mut r = wet_reverb();
            r.set_width(width);
            let (l, rr) = run_impulse(&mut r, 12_000);
            l.iter().zip(&rr).map(|(a, b)| (a - b).abs()).sum::<f32>()
        };
        assert!(diff(0.0) < 1e-6);
        assert!(diff(1.0) > 0.01);
    }

    #[test]
    fn predelay_shifts_the_onset() {
        let mut r = wet_reverb();
        r.set_predelay_ms(10.0);
        let (l, _) = run_impulse(&mut r, 4000);
        assert!(l[..480].iter().all(|x| *x == 0.0));
        assert!(peak(&l[480..]) > 0.0);
    }

    #[test]
    fn damping_reduces_high_frequency_tail() {
        let energy = |damp: f32| {
            let mut r = wet_reverb();
            r.set_damping(damp);
            let (l, _) = run_impulse(&mut r, 24_000);
            // Differenzsignal als grobes Mass fuer hohe Anteile
            l.windows(2).map(|w| (w[1] - w[0]).powi(2)).sum::<f32>()
        };
        assert!(energy(0.9) < energy(0.1));
    }

    #[test]
    fn reset_clears_tail() {
        let mut r = wet_reverb();
        let _ = run_impulse(&mut r, 1000);
        r.reset();
        let (mut l, mut rr) = (vec![0.0; 5000], vec![0.0; 5000]);
        r.process(&mut l, &mut rr);
        assert!(l.iter().chain(&rr).all(|x| *x == 0.0));
    }

    #[test]
    fn loud_and_invalid_input_stays_finite() {
        let mut r = wet_reverb();
        r.set_room_size(5.0);
        r.set_damping(f32::NAN);
        r.set_predelay_ms(1.0e9);
        let mut l = vec![1.0; 48_000];
        let mut rr = vec![1.0; 48_000];
        l[10] = f32::NAN;
        rr[20] = f32::INFINITY;
        r.process(&mut l, &mut rr);
        assert!(l.iter().chain(&rr).all(|x| x.is_finite()));
        assert!(peak(&l) < 100.0);
    }

    #[test]
    fn sample_rate_change_is_safe() {
        let mut r = Reverb::new(44_100.0, 96_000.0);
        r.set_sample_rate(96_000.0);
        let _ = run_impulse(&mut r, 5000);
        r.set_sample_rate(1.0e9);
        r.set_sample_rate(f32::NAN);
        let (l, _) = run_impulse(&mut r, 5000);
        assert!(l.iter().all(|x| x.is_finite()));
    }

    /// Groesster Sprung im Fenster um `at`, einmal mit Wechsel, einmal je fuer beide festen
    /// Einstellungen. Ein Wechsel darf nicht staerker springen als das Signal selbst.
    fn switch_steps(set: impl Fn(&mut Reverb, f32), from: f32, to: f32) -> (f32, f32) {
        let input: Vec<f32> = sine(100.0, 24_000).iter().map(|x| x * 0.5).collect();
        let at = 12_120;
        let fresh = |v: f32| {
            let mut r = Reverb::new(SR, SR);
            r.set_mix(0.5);
            set(&mut r, v);
            r
        };
        let window = at - 200..at + 2400;
        let out = run_with_change(&mut fresh(from), &input, at, |r| set(r, to));
        let switched = max_step(&out[window.clone()]);
        let steady = [from, to]
            .map(|v| max_step(&run_with_change(&mut fresh(v), &input, 0, |_| {})[window.clone()]))
            .into_iter()
            .fold(0.0, f32::max);
        (switched, steady)
    }

    #[test]
    fn mix_change_glides() {
        let (switched, steady) = switch_steps(Reverb::set_mix, 0.0, 1.0);
        assert!(switched < steady * 1.2 + 1e-3, "{switched} gegen {steady}");
    }

    #[test]
    fn width_change_glides() {
        let (switched, steady) = switch_steps(Reverb::set_width, 0.0, 1.0);
        assert!(switched < steady * 1.2 + 1e-3, "{switched} gegen {steady}");
    }

    #[test]
    fn room_and_damping_changes_do_not_jump() {
        // Beide wirken nur in der Rueckkopplung der Kammfilter, ein Sprung verteilt sich dort
        // und erscheint nicht am Ausgang. Sie brauchen keine Glaettung.
        let (switched, steady) = switch_steps(Reverb::set_room_size, 0.0, 1.0);
        assert!(
            switched < steady * 1.2 + 1e-3,
            "Raum: {switched} gegen {steady}"
        );
        let (switched, steady) = switch_steps(Reverb::set_damping, 1.0, 0.0);
        assert!(
            switched < steady * 1.2 + 1e-3,
            "Daempfung: {switched} gegen {steady}"
        );
    }

    /// Knick in der Wellenform: groesste zweite Differenz, geteilt durch die Spitze.
    fn worst_bend(x: &[f32]) -> f32 {
        let bend = x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs());
        bend.fold(0.0, f32::max) / peak(x)
    }

    /// Spielt `hz` nur nass und dreht die Vorverzoegerung nach `turns` (Sample, ms). Liefert den
    /// Knick je Seite ab dem ersten Wechsel, geteilt durch den Knick desselben Tons ohne Wechsel.
    fn predelay_bend(hz: f32, room: f32, from: f32, turns: &[(usize, f32)]) -> f32 {
        let input: Vec<f32> = sine(hz, 72_000).iter().map(|x| x * 0.5).collect();
        let play = |turns: &[(usize, f32)]| {
            let mut r = wet_reverb();
            r.set_room_size(room);
            r.set_predelay_ms(from);
            let (mut left, mut right) = (input.clone(), input.clone());
            let mut at = 0;
            for &(next, ms) in turns.iter().chain(&[(input.len(), from)]) {
                r.process(&mut left[at..next], &mut right[at..next]);
                r.set_predelay_ms(ms);
                at = next;
            }
            // Die Spruenge fallen in den eingeschwungenen Hall.
            [left, right].map(|x| worst_bend(&x[40_000..]))
        };
        let (moved, calm) = (play(turns), play(&[]));
        (moved[0] / calm[0]).max(moved[1] / calm[1])
    }

    /// Die Toene sind krumm: nach 200 ms steht keiner wieder in derselben Phase, sonst faende der
    /// Test den Sprung nicht.
    #[test]
    fn predelay_changes_do_not_click() {
        let fast: Vec<(usize, f32)> = (0..150)
            .map(|i| (44_000 + 64 * i, (i as f32 * 0.7).sin().abs() * 200.0))
            .collect();
        let mut found = Vec::new();
        for hz in [41.3, 223.7, 1_003.1] {
            for room in [0.0, 1.0] {
                for (what, from, turns) in [
                    ("200 auf 0 ms", 200.0, &[(44_000, 0.0)][..]),
                    ("0 auf 200 ms", 0.0, &[(44_000, 200.0)][..]),
                    ("schnell gedreht", 0.0, &fast[..]),
                ] {
                    let bend = predelay_bend(hz, room, from, turns);
                    if bend > 3.0 {
                        found.push(format!("{hz} Hz, Raum {room}, {what}: {bend:.1}"));
                    }
                }
            }
        }
        assert!(found.is_empty(), "{found:#?}");
    }

    /// Wer waehrend der Blende weiterdreht, landet auf dem letzten Wert, ein `reset` mittendrin
    /// ebenso.
    #[test]
    fn the_last_predelay_wins() {
        for reset in [false, true] {
            let mut turned = wet_reverb();
            for ms in [50.0, 200.0, 120.0, 30.0] {
                turned.process(&mut [0.0; 300], &mut [0.0; 300]);
                turned.set_predelay_ms(ms);
            }
            if reset {
                turned.process(&mut [0.0; 300], &mut [0.0; 300]);
                turned.reset();
            } else {
                turned.process(&mut [0.0; 4_800], &mut [0.0; 4_800]);
            }
            let mut fresh = wet_reverb();
            fresh.set_predelay_ms(30.0);
            let (got, want) = (
                run_impulse(&mut turned, 9_600),
                run_impulse(&mut fresh, 9_600),
            );
            assert!(got == want, "reset {reset}");
        }
    }

    #[test]
    fn mix_settles_exactly_on_the_target() {
        let input: Vec<f32> = sine(100.0, 24_000).iter().map(|x| x * 0.5).collect();
        let mut r = wet_reverb();
        r.set_mix(0.0);
        let out = run_with_change(&mut r, &input, 4000, |r| r.set_mix(1.0));
        let wet = run_with_change(&mut wet_reverb(), &input, 0, |_| {});
        assert_eq!(out[20_000..], wet[20_000..]);
    }

    #[test]
    fn turning_room_and_damping_quickly_does_not_click() {
        for hz in [41.3, 223.7] {
            for (what, set) in [
                ("Raum", Reverb::set_room_size as fn(&mut Reverb, f32)),
                ("Daempfung", Reverb::set_damping),
            ] {
                let make = || {
                    let mut r = wet_reverb();
                    r.set_room_size(0.9);
                    r
                };
                let click = turn_click(make, set, hz);
                assert!(click < 1.0, "{what}, {hz} Hz: {click}");
            }
        }
    }
}
