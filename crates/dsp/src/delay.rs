//! Stereo Delay mit Tempo Sync, Ping Pong und Daempfung im Rueckkopplungspfad.
//!
//! Der Puffer wird im Konstruktor fuer die maximale Zeit bei der maximalen
//! Abtastrate angelegt. Danach allokiert nichts mehr. Zeitaenderungen laufen
//! ueber eine Glaettung mit interpolierter Lesestelle, damit es nicht knackt. Grosse Spruenge der
//! Zeit blenden zu einer neuen Lesestelle, sonst raste sie durch den ganzen Puffer.
//! Mischung, Rueckkopplung und Daempfung gleiten ebenfalls (Einpol, 5 ms), vor dem
//! ersten Block springen alle Werte direkt.

use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, Smoothed, coef, ramp_len};
use std::f32::consts::TAU;

/// Notenwert fuer die Tempo Synchronisation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteDivision {
    /// Ganze Note.
    Whole,
    /// Halbe Note.
    Half,
    /// Viertelnote.
    Quarter,
    /// Achtelnote.
    Eighth,
    /// Sechzehntelnote.
    Sixteenth,
    /// Punktierte Achtel.
    DottedEighth,
    /// Achteltriole.
    TripletEighth,
}

impl NoteDivision {
    /// Laenge in Schlaegen (Viertelnoten).
    fn beats(self) -> f32 {
        match self {
            Self::Whole => 4.0,
            Self::Half => 2.0,
            Self::Quarter => 1.0,
            Self::Eighth => 0.5,
            Self::Sixteenth => 0.25,
            Self::DottedEighth => 0.75,
            Self::TripletEighth => 1.0 / 3.0,
        }
    }
}

/// Zeitkonstante der Zeitglaettung in Sekunden.
const SMOOTH_SECONDS: f32 = 0.03;
/// Zeitkonstante, mit der die Lesestelle beschleunigt und bremst, in Sekunden. Hoechstens ein
/// Viertel von [`SMOOTH_SECONDS`], sonst schwingt sie ueber das Ziel.
const INERTIA_SECONDS: f32 = 0.006;
/// Zeitkonstante der Glaettung von Mischung, Rueckkopplung und Daempfung in Sekunden.
const PARAM_SMOOTH_SECONDS: f32 = 0.005;
/// Ab dieser Aenderung der Zeit blendet die Lesestelle ueber, statt zu gleiten, in Sekunden.
const GLIDE_SECONDS: f32 = 0.03;
/// Dauer dieser Blende in Sekunden.
const FADE_SECONDS: f32 = 0.03;
/// Obergrenze der Rueckkopplung, bleibt unter 1 damit die Fahne abklingt.
const MAX_FEEDBACK: f32 = 0.95;

/// Ersetzt NaN durch einen Standardwert und begrenzt auf den Bereich.
fn clean(x: f32, default: f32, lo: f32, hi: f32) -> f32 {
    if x.is_nan() { default } else { x.clamp(lo, hi) }
}

/// Stereo Delay.
pub struct Delay {
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write: usize,
    sample_rate: f32,
    max_sample_rate: f32,
    max_time_ms: f32,
    time_ms: f32,
    /// Aktuelle, geglaettete Verzoegerung in Samples.
    current: f32,
    /// Ziel der Glaettung in Samples.
    target: f32,
    /// Bewegung der Lesestelle in Samples je Sample.
    speed: f32,
    /// Vorige Lesestelle, aus der `fade` gerade ausblendet, und ihre Bewegung.
    leaving: f32,
    leaving_speed: f32,
    /// Anteil der neuen Lesestelle.
    fade: Ramp,
    /// Vor dem ersten Block springen Zeitaenderungen direkt.
    primed: bool,
    feedback: Smoothed,
    mix: Smoothed,
    /// Anteil von Ping Pong, 0 oder 1, dazwischen nur beim Umschalten.
    ping_pong: Smoothed,
    damping_hz: f32,
    damp_coef: Smoothed,
    smooth_coef: f32,
    inertia: f32,
    param_coef: f32,
    lp_l: f32,
    lp_r: f32,
}

impl Delay {
    /// Legt den Puffer fuer `max_time_ms` bei `max_sample_rate` an.
    pub fn new(sample_rate: f32, max_sample_rate: f32, max_time_ms: f32) -> Self {
        let max_sample_rate = clean(max_sample_rate, 48_000.0, 8_000.0, 768_000.0);
        let max_time_ms = clean(max_time_ms, 1000.0, 1.0, 60_000.0);
        let len = (max_time_ms * max_sample_rate / 1000.0).ceil() as usize + 4;
        let mut d = Self {
            buf_l: prefaulted_line(len),
            buf_r: prefaulted_line(len),
            write: 0,
            sample_rate: 48_000.0,
            max_sample_rate,
            max_time_ms,
            time_ms: 250.0f32.min(max_time_ms),
            current: 1.0,
            target: 1.0,
            speed: 0.0,
            leaving: 1.0,
            leaving_speed: 0.0,
            fade: Ramp::new(1.0, 1),
            primed: false,
            feedback: Smoothed::new(0.35),
            mix: Smoothed::new(0.3),
            ping_pong: Smoothed::new(0.0),
            damping_hz: 8_000.0,
            damp_coef: Smoothed::new(1.0),
            smooth_coef: 0.0,
            inertia: 1.0,
            param_coef: 1.0,
            lp_l: 0.0,
            lp_r: 0.0,
        };
        d.set_sample_rate(sample_rate);
        d
    }

    /// Delayzeit in Millisekunden.
    pub fn set_time_ms(&mut self, ms: f32) {
        self.time_ms = clean(ms, self.time_ms, 0.0, self.max_time_ms);
        self.update_target();
    }

    /// Delayzeit als Notenwert bei gegebenem Tempo.
    pub fn set_sync(&mut self, division: NoteDivision, bpm: f32) {
        let bpm = clean(bpm, 120.0, 20.0, 400.0);
        self.set_time_ms(60_000.0 / bpm * division.beats());
    }

    /// Rueckkopplung, 0 bis 0.95.
    pub fn set_feedback(&mut self, feedback: f32) {
        self.feedback.set(feedback, 0.0, MAX_FEEDBACK, !self.primed);
    }

    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {
        self.mix.set(mix, 0.0, 1.0, !self.primed);
    }

    /// Schaltet Ping Pong ein oder aus.
    pub fn set_ping_pong(&mut self, on: bool) {
        let target = if on { 1.0 } else { 0.0 };
        self.ping_pong.set(target, 0.0, 1.0, !self.primed);
    }

    /// Grenzfrequenz der Daempfung im Rueckkopplungspfad.
    pub fn set_damping_hz(&mut self, hz: f32) {
        self.damping_hz = clean(hz, self.damping_hz, 100.0, 20_000.0);
        self.update_coefs();
    }

    fn update_target(&mut self) {
        let max = (self.buf_l.len() - 3) as f32;
        self.target = (self.time_ms * self.sample_rate / 1000.0).clamp(1.0, max);
        if !self.primed {
            self.current = self.target;
        }
    }

    fn update_coefs(&mut self) {
        let nyquist_ish = self.sample_rate * 0.45;
        let hz = self.damping_hz.min(nyquist_ish);
        let damp = 1.0 - (-TAU * hz / self.sample_rate).exp();
        self.damp_coef.set(damp, 0.0, 1.0, !self.primed);
        self.smooth_coef = 1.0 - (-1.0 / (SMOOTH_SECONDS * self.sample_rate)).exp();
        self.inertia = coef(INERTIA_SECONDS, self.sample_rate);
        self.param_coef = coef(PARAM_SMOOTH_SECONDS, self.sample_rate);
    }

    fn settle_fade(&mut self) {
        self.speed = 0.0;
        self.fade = Ramp::new(1.0, ramp_len(FADE_SECONDS, self.sample_rate));
    }

    /// Liest `delay` Samples zurueck mit linearer Interpolation.
    fn read(buf: &[f32], write: usize, delay: f32) -> f32 {
        let len = buf.len();
        let whole = delay as usize;
        let frac = delay - whole as f32;
        let a = buf
            .get((write + len - whole % len) % len)
            .copied()
            .unwrap_or(0.0);
        let b = buf
            .get((write + len - (whole + 1) % len) % len)
            .copied()
            .unwrap_or(0.0);
        a + (b - a) * frac
    }
}

impl Effect for Delay {
    fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write = 0;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
        self.primed = false;
        self.current = self.target;
        self.feedback.snap();
        self.mix.snap();
        self.damp_coef.snap();
        self.ping_pong.snap();
        self.settle_fade();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = clean(sr, 48_000.0, 8_000.0, self.max_sample_rate);
        self.update_coefs();
        self.update_target();
        self.current = self.target;
        self.damp_coef.snap();
        self.settle_fade();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let len = self.buf_l.len();
        let most = (len - 3) as f32;
        let glide = GLIDE_SECONDS * self.sample_rate;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_l = sanitize(*l);
            let in_r = sanitize(*r);

            let diff = self.target - self.current;
            if diff.abs() < 0.01 && self.speed.abs() < 1e-3 {
                self.current = self.target;
                self.speed = 0.0;
            } else if diff.abs() >= glide && self.fade.is_settled() {
                self.leaving = self.current;
                self.leaving_speed = self.speed;
                self.current = self.target;
                self.speed = 0.0;
                self.fade.set_target(0.0);
                self.fade.snap();
                self.fade.set_target(1.0);
            } else {
                // Weiter weg wartet sie auf das Ende der Blende.
                let near = diff.abs() < glide;
                let wanted = if near { diff * self.smooth_coef } else { 0.0 };
                self.speed += (wanted - self.speed) * self.inertia;
                self.current = (self.current + self.speed).clamp(1.0, most);
            }

            let mut wet_l = Self::read(&self.buf_l, self.write, self.current);
            let mut wet_r = Self::read(&self.buf_r, self.write, self.current);
            if !self.fade.is_settled() {
                self.leaving_speed -= self.leaving_speed * self.inertia;
                self.leaving = (self.leaving + self.leaving_speed).clamp(1.0, most);
                let g = self.fade.tick();
                let g = g * g * (3.0 - 2.0 * g);
                let old_l = Self::read(&self.buf_l, self.write, self.leaving);
                let old_r = Self::read(&self.buf_r, self.write, self.leaving);
                wet_l = old_l + (wet_l - old_l) * g;
                wet_r = old_r + (wet_r - old_r) * g;
            }

            let k = self.param_coef;
            let damp = self.damp_coef.next(k);
            let feedback = self.feedback.next(k);
            let mix = self.mix.next(k);

            self.lp_l = sanitize(self.lp_l + (wet_l - self.lp_l) * damp);
            self.lp_r = sanitize(self.lp_r + (wet_r - self.lp_r) * damp);

            let straight = (in_l + self.lp_l * feedback, in_r + self.lp_r * feedback);
            let mono = (in_l + in_r) * 0.5;
            let crossed = (mono + self.lp_r * feedback, self.lp_l * feedback);
            let ping_pong = self.ping_pong.next(k);
            // Die Enden liefern genau einen der beiden Wege.
            let mix_in = |a: f32, b: f32| {
                if ping_pong <= 0.0 {
                    a
                } else if ping_pong >= 1.0 {
                    b
                } else {
                    a + (b - a) * ping_pong
                }
            };
            let feed_l = mix_in(straight.0, crossed.0);
            let feed_r = mix_in(straight.1, crossed.1);
            if let Some(slot) = self.buf_l.get_mut(self.write) {
                *slot = sanitize(feed_l);
            }
            if let Some(slot) = self.buf_r.get_mut(self.write) {
                *slot = sanitize(feed_r);
            }
            self.write = (self.write + 1) % len;

            let dry = 1.0 - mix;
            *l = sanitize(in_l * dry + wet_l * mix);
            *r = sanitize(in_r * dry + wet_r * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{max_step, run_with_change, sine, turn_click};

    use crate::testutil::SR;

    fn delay() -> Delay {
        Delay::new(SR, SR, 4000.0)
    }

    fn impulse(len: usize) -> (Vec<f32>, Vec<f32>) {
        let mut l = vec![0.0; len];
        l[0] = 1.0;
        (l.clone(), l)
    }

    #[test]
    fn impulse_appears_at_delay_offset() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.0);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(2000);
        d.process(&mut l, &mut r);
        let offset = 480; // 10 ms bei 48 kHz
        for (i, (a, b)) in l.iter().zip(&r).enumerate() {
            let want = if i == offset { 1.0 } else { 0.0 };
            assert!((a - want).abs() < 1e-5, "links bei {i}: {a}");
            assert!((b - want).abs() < 1e-5, "rechts bei {i}: {b}");
        }
    }

    #[test]
    fn feedback_repeats_and_decays() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.5);
        d.set_damping_hz(20_000.0);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(2000);
        d.process(&mut l, &mut r);
        let first = l[480].abs();
        let second = l[960].abs();
        let third = l[1440].abs();
        assert!(first > 0.9);
        assert!(second > 0.1 && second < first);
        assert!(third > 0.01 && third < second);
    }

    #[test]
    fn long_run_decays_to_silence() {
        let mut d = delay();
        d.set_time_ms(5.0);
        d.set_feedback(0.9);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(48_000);
        d.process(&mut l, &mut r);
        let (mut l, mut r) = (vec![0.0; 48_000 * 4], vec![0.0; 48_000 * 4]);
        d.process(&mut l, &mut r);
        let tail = l[l.len() - 1000..]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(tail < 1e-3, "Schwanz {tail}");
        assert!(l.iter().all(|x| x.is_finite()));
    }

    #[test]
    fn mix_zero_is_dry() {
        let mut d = delay();
        d.set_mix(0.0);
        d.set_time_ms(3.0);
        let src: Vec<f32> = (0..500).map(|i| (i as f32 * 0.1).sin() * 0.5).collect();
        let (mut l, mut r) = (src.clone(), src.clone());
        d.process(&mut l, &mut r);
        assert_eq!(l, src);
        assert_eq!(r, src);
    }

    #[test]
    fn sync_quarter_note_at_120_bpm_is_500_ms() {
        let mut d = delay();
        d.set_sync(NoteDivision::Quarter, 120.0);
        d.set_feedback(0.0);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(30_000);
        d.process(&mut l, &mut r);
        assert!((l[24_000] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn ping_pong_alternates_channels() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.6);
        d.set_damping_hz(20_000.0);
        d.set_ping_pong(true);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(2000);
        d.process(&mut l, &mut r);
        assert!(l[480].abs() > 0.5 && r[480].abs() < 1e-5);
        assert!(r[960].abs() > 0.1 && l[960].abs() < 1e-5);
        assert!(l[1440].abs() > 0.01 && r[1440].abs() < 1e-5);
    }

    #[test]
    fn damping_darkens_repeats() {
        let run = |hz: f32| {
            let mut d = delay();
            d.set_time_ms(10.0);
            d.set_feedback(0.8);
            d.set_damping_hz(hz);
            d.set_mix(1.0);
            let (mut l, mut r) = impulse(1500);
            d.process(&mut l, &mut r);
            l[960].abs()
        };
        assert!(run(500.0) < run(18_000.0));
    }

    #[test]
    fn time_change_is_smooth() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.0);
        d.set_mix(1.0);
        let mut l = vec![0.0; 48_000];
        let mut r = l.clone();
        let mut prev = 0.0f32;
        // Sinus einspeisen, Zeit mitten im Lauf umstellen
        for i in 0..10 {
            if i == 5 {
                d.set_time_ms(25.0);
            }
            for j in 0..4800 {
                let n = i * 4800 + j;
                l[n] = (n as f32 * 0.05).sin();
                r[n] = l[n];
            }
            let (a, b) = (
                &mut l[i * 4800..(i + 1) * 4800],
                &mut r[i * 4800..(i + 1) * 4800],
            );
            d.process(a, b);
        }
        for x in &l[..48_000] {
            assert!((x - prev).abs() < 0.2, "Sprung {prev} -> {x}");
            prev = *x;
        }
    }

    #[test]
    fn extreme_values_never_panic_and_stay_finite() {
        let mut d = delay();
        d.set_time_ms(1.0e9);
        d.set_feedback(5.0);
        d.set_mix(3.0);
        d.set_damping_hz(f32::NAN);
        let mut l = vec![f32::NAN; 300];
        let mut r = vec![f32::INFINITY; 200];
        d.process(&mut l, &mut r);
        assert!(l[..200].iter().chain(&r).all(|x| x.is_finite()));
    }

    #[test]
    fn reset_clears_tail() {
        let mut d = delay();
        d.set_time_ms(10.0);
        d.set_feedback(0.8);
        d.set_mix(1.0);
        let (mut l, mut r) = impulse(100);
        d.process(&mut l, &mut r);
        d.reset();
        let (mut l, mut r) = (vec![0.0; 2000], vec![0.0; 2000]);
        d.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|x| *x == 0.0));
    }

    /// 100 Hz Sinus mit 0.5, durch 5 ms Verzoegerung genau gegenphasig. Bei Frame 4920 liegt die
    /// Differenz zwischen Trocken und Effekt auf ihrem Maximum.
    fn glide_input() -> Vec<f32> {
        sine(100.0, 14_400).iter().map(|x| x * 0.5).collect()
    }

    fn glide_delay(feedback: f32, mix: f32) -> Delay {
        let mut d = delay();
        d.set_time_ms(5.0);
        d.set_damping_hz(20_000.0);
        d.set_feedback(feedback);
        d.set_mix(mix);
        d
    }

    #[test]
    fn mix_change_glides_and_settles_on_the_target() {
        let input = glide_input();
        let out = run_with_change(&mut glide_delay(0.0, 0.0), &input, 4920, |d| d.set_mix(1.0));
        // Ohne Glaettung springt der Ausgang hier um fast 1.0.
        let step = max_step(&out);
        assert!(step < 0.02, "Sprung bei der Mischung: {step}");
        let wet = run_with_change(&mut glide_delay(0.0, 1.0), &input, 0, |_| {});
        assert_eq!(out[12_000..], wet[12_000..], "Mischung steht am Ende auf 1");
    }

    #[test]
    fn feedback_change_glides() {
        let input = glide_input();
        let out = run_with_change(&mut glide_delay(0.0, 1.0), &input, 4920, |d| {
            d.set_feedback(0.9)
        });
        let step = max_step(&out[4000..]);
        assert!(step < 0.02, "Sprung bei der Rueckkopplung: {step}");
    }

    #[test]
    fn damping_change_glides() {
        let input = glide_input();
        let mut d = glide_delay(0.9, 1.0);
        d.set_damping_hz(100.0);
        let out = run_with_change(&mut d, &input, 4920, |d| d.set_damping_hz(20_000.0));
        let step = max_step(&out[4000..]);
        assert!(step < 0.02, "Sprung bei der Daempfung: {step}");
    }

    #[test]
    fn turning_the_time_quickly_does_not_click() {
        for hz in [41.3, 223.7, 501.9] {
            for (low, high) in [(1.0f32, 2_000.0f32), (20.0, 45.0)] {
                let make = || {
                    let mut d = Delay::new(SR, SR, 2_000.0);
                    d.set_mix(1.0);
                    d.set_feedback(0.7);
                    d
                };
                let set = |d: &mut Delay, t: f32| d.set_time_ms(low * (high / low).powf(t));
                let click = turn_click(make, set, hz);
                assert!(click < 1.0, "{hz} Hz, {low} bis {high} ms: {click}");
            }
        }
    }
}
