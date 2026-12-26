//! Echo mit Bandklang.
//!
//! Verfahren: Eine Verzoegerungsleitung wird mit kubischer Interpolation gelesen, deshalb darf
//! die Lesestelle wandern. Gleichlauf bewegt sie mit einer langsamen (0,7 Hz) und einer schnellen
//! (6,1 Hz) Schwingung um hoechstens rund 1 Prozent der Tonhoehe. Aendert sich die Zeit, gleitet
//! die Lesestelle wie ein Band, das schneller oder langsamer laeuft, die Tonhoehe zieht dabei mit.
//!
//! Das gelesene Echo geht durch Hochpass und Tiefpass, wird mit dem Feedback gewichtet und mit
//! dem Eingang wieder geschrieben. Jede Wiederholung wird so duenner und dumpfer. Beim Schreiben
//! wirkt eine Kennlinie, die leise Signale unveraendert laesst. Mit der Saettigung biegt sie
//! frueher ab (0 Prozent: ab 0,7, Vorgabe: ab 0,42, 100 Prozent: sofort) und begrenzt tiefer (1,
//! 0,85 und 0,33). Einen Sinus mit Spitze 0,9 macht die Vorgabe rund 1 dB leiser. Ab etwa
//! 100 Prozent Feedback schwingt der Weg von selbst, die Kennlinie haelt den Pegel dabei fest (Spitzen unter 2).
//! Die Kennlinie laeuft ohne doppelte Rate, ihre Spiegelungen daempft der Tiefpass im Rueckweg.
//!
//! Ping Pong gibt die Monosumme auf die linke Seite und tauscht im Rueckweg die Kanaele.
//!
//! Mix: Bis zur Haelfte bleibt das Trockensignal voll und das Echo kommt dazu, danach sinkt das
//! Trockensignal. Leiser wird die Spur dadurch beim Aufdrehen nicht.

use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, coef, ramp_len};
use std::f32::consts::TAU;

const MAX_TIME_MS: f32 = 2_000.0;

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 8] = [
    Param::log("Zeit", (20.0, MAX_TIME_MS), 380.0, Unit::Ms),
    Param::linear("Feedback", (0.0, 1.2), 0.4, Unit::Percent),
    Param::log("Hochpass", (20.0, 2_000.0), 120.0, Unit::Hz),
    Param::log("Tiefpass", (500.0, 18_000.0), 5_000.0, Unit::Hz),
    Param::percent("Gleichlauf", 0.25),
    Param::percent("Sättigung", 0.3),
    Param::toggle("Ping Pong", false),
    Param::percent("Mix", 0.25),
];

const GLIDE_SECS: f32 = 0.02;
/// Dauer einer Fahrt der Filter in Sekunden und Abstand ihrer Schritte in Samples.
const SWEEP_SECS: f32 = 0.1;
const SWEEP_EVERY: u32 = 8;
/// Zeitkonstante, mit der die Lesestelle einer neuen Zeit folgt, und ihr groesstes Tempo in
/// Samples je Sample (0,5 ist eine Quinte nach oben oder eine Oktave nach unten).
const SLEW_SECS: f32 = 0.12;
const MAX_SLEW: f64 = 0.5;
/// Zeitkonstante, mit der das Band schneller oder langsamer wird.
const INERTIA_SECS: f32 = 0.01;
/// Gleichlauf: Frequenz in Hz und groesster Weg in Sekunden.
const WOW: (f32, f32) = (0.7, 0.001_6);
const FLUTTER: (f32, f32) = (6.1, 0.000_08);
/// Zusaetzliche Laenge der Leitung in ms fuer Gleichlauf und Interpolation.
const SPARE_MS: f32 = 4.0;
const BUTTER2_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
const INPUT_LIMIT: f32 = 1_000.0;

/// Grenzfrequenz, die in Oktaven gleitet.
///
/// [`Biquad`] blendet bei neuen Werten in 5 ms die Koeffizienten ueber. Bei grossen Spruengen
/// eines Hochpasses liegen dazwischen Filter mit starker Ueberhoehung. Hier wandert stattdessen
/// die Frequenz, jeder Zwischenstand ist ein normales Filter.
pub(super) struct Sweep {
    pitch: Ramp,
    until_update: u32,
}

impl Sweep {
    pub(super) fn new(hz: f32, sr: f32) -> Self {
        Self {
            pitch: Ramp::new(hz.log2(), ramp_len(SWEEP_SECS, sr)),
            until_update: 0,
        }
    }

    pub(super) fn set(&mut self, hz: f32) {
        self.pitch.set_target(hz.log2());
    }

    /// Springt auf das Ziel und liefert es.
    pub(super) fn snap(&mut self) -> f32 {
        self.pitch.snap();
        self.until_update = 0;
        self.pitch.get().exp2()
    }

    /// Ein Sample weiter. Liefert alle [`SWEEP_EVERY`] Samples eine neue Frequenz, solange sie sich
    /// bewegt, zuletzt genau das Ziel.
    pub(super) fn tick(&mut self) -> Option<f32> {
        if self.pitch.is_settled() && self.until_update == 0 {
            return None;
        }
        self.pitch.tick();
        if self.until_update == 0 {
            self.until_update = SWEEP_EVERY;
        }
        self.until_update -= 1;
        (self.until_update == 0).then(|| self.pitch.get().exp2())
    }
}

/// Stellt Filter ohne eigene Ueberblendung auf `hz`.
pub(super) fn tune_now(filter: &mut Biquad, hz: f32, q: f32) {
    filter.set_params(hz, q, 0.0);
    filter.snap();
}

/// Kennlinie des Bandes: Steigung 1, linear bis `knee / drive`, Grenze bei `1 / drive`.
fn tape(x: f32, drive: f32, knee: f32) -> f32 {
    let v = x * drive;
    let a = v.abs();
    if a <= knee {
        x
    } else {
        let room = 1.0 - knee;
        (knee + room * ((a - knee) / room).tanh()).copysign(v) / drive
    }
}

/// Liest `delay` Samples vor `write` mit kubischer Interpolation (Hermite).
fn read(line: &[f32], write: usize, delay: f64) -> f32 {
    let len = line.len();
    let whole = delay as usize;
    let t = (delay - whole as f64) as f32;
    // `delay` liegt zwischen 2 und len - 3, die Differenz bleibt positiv.
    let at = |back: usize| {
        let i = (write + len).saturating_sub(back);
        let i = if i >= len { i - len } else { i };
        line.get(i).copied().unwrap_or(0.0)
    };
    let (y0, y1, y2, y3) = (
        at(whole.saturating_sub(1)),
        at(whole),
        at(whole + 1),
        at(whole + 2),
    );
    let c1 = 0.5 * (y2 - y0);
    let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
    let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
    ((c3 * t + c2) * t + c1) * t + y1
}

/// Bandecho.
pub struct TapeEcho {
    values: [f32; PARAMS.len()],
    sample_rate: f32,
    max_sample_rate: f32,
    primed: bool,
    lines: [Vec<f32>; 2],
    write: usize,
    /// Lesestelle und ihr Ziel in Samples. Doppelt genau, sonst gehen die kleinen Schritte kurz
    /// vor dem Ziel in der Rundung verloren und die Lesestelle bleibt daneben stehen.
    delay: f64,
    /// Aenderung von `delay` je Sample.
    speed: f64,
    inertia: f64,
    target: f64,
    slew: f64,
    phases: [f32; 2],
    feedback: Ramp,
    wow: Ramp,
    drive: Ramp,
    knee: Ramp,
    cross: Ramp,
    dry: Ramp,
    wet: Ramp,
    high: Sweep,
    low: Sweep,
    high_pass: [Biquad; 2],
    low_pass: [Biquad; 2],
}

impl TapeEcho {
    /// Baut den Effekt und legt die Leitungen fuer die laengste Zeit bei `sample_rate` an.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 768_000.0)
        } else {
            48_000.0
        };
        let values = PARAMS.map(|p| p.default);
        let len = ((MAX_TIME_MS + SPARE_MS) * 0.001 * sr).ceil() as usize + 8;
        let filter = |kind, hz| [0, 1].map(|_| Biquad::new(sr, kind, hz, BUTTER2_Q, 0.0));
        let mut fx = Self {
            values,
            sample_rate: sr,
            max_sample_rate: sr,
            primed: false,
            lines: [0, 1].map(|_| prefaulted_line(len)),
            write: 0,
            delay: 1.0,
            speed: 0.0,
            inertia: 1.0,
            target: 1.0,
            slew: 0.0,
            phases: [0.0; 2],
            feedback: Ramp::new(0.0, 1),
            wow: Ramp::new(0.0, 1),
            drive: Ramp::new(1.0, 1),
            knee: Ramp::new(0.0, 1),
            cross: Ramp::new(0.0, 1),
            dry: Ramp::new(1.0, 1),
            wet: Ramp::new(0.0, 1),
            high: Sweep::new(values[2], sr),
            low: Sweep::new(values[3], sr),
            high_pass: filter(FilterKind::HighPass, values[2]),
            low_pass: filter(FilterKind::LowPass, values[3]),
        };
        fx.set_sample_rate(sr);
        fx
    }

    fn apply(&mut self) {
        let [time, feedback, high, low, wow, saturation, ping_pong, mix] = self.values;
        self.target = f64::from(time) * 0.001 * f64::from(self.sample_rate);
        self.feedback.set_target(feedback);
        self.wow.set_target(wow);
        self.drive.set_target(1.0 + 2.0 * saturation * saturation);
        self.knee.set_target(0.7 * (1.0 - saturation));
        self.cross.set_target(ping_pong);
        self.dry.set_target((2.0 - 2.0 * mix).min(1.0));
        self.wet.set_target((2.0 * mix).min(1.0));
        self.high.set(high);
        self.low.set(low);
        if !self.primed {
            self.snap();
        }
    }

    fn ramps(&mut self) -> [&mut Ramp; 7] {
        [
            &mut self.feedback,
            &mut self.wow,
            &mut self.drive,
            &mut self.knee,
            &mut self.cross,
            &mut self.dry,
            &mut self.wet,
        ]
    }

    fn snap(&mut self) {
        self.delay = self.target;
        self.speed = 0.0;
        self.ramps().into_iter().for_each(Ramp::snap);
        let (high, low) = (self.high.snap(), self.low.snap());
        self.tune(Some(high), Some(low));
    }

    fn tune(&mut self, high: Option<f32>, low: Option<f32>) {
        for (filters, hz) in [(&mut self.high_pass, high), (&mut self.low_pass, low)] {
            if let Some(hz) = hz {
                filters.iter_mut().for_each(|f| tune_now(f, hz, BUTTER2_Q));
            }
        }
    }

    /// Lesestelle des naechsten Samples mit Gleichlauf.
    fn next_delay(&mut self) -> f64 {
        let wanted = ((self.target - self.delay) * self.slew).clamp(-MAX_SLEW, MAX_SLEW);
        self.speed += (wanted - self.speed) * self.inertia;
        self.delay += self.speed;
        if (self.target - self.delay).abs() < 0.01 && self.speed.abs() < 1e-3 {
            self.delay = self.target;
            self.speed = 0.0;
        }
        let amount = self.wow.tick() * self.sample_rate;
        let mut delay = self.delay;
        if amount > 0.0 {
            for (phase, (hz, way)) in self.phases.iter_mut().zip([WOW, FLUTTER]) {
                *phase += hz / self.sample_rate;
                if *phase >= 1.0 {
                    *phase -= 1.0;
                }
                delay += f64::from((*phase * TAU).sin() * way * amount);
            }
        }
        let max = self.lines[0].len().saturating_sub(4) as f64;
        delay.clamp(2.0, max)
    }
}

impl Effect for TapeEcho {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.lines.iter_mut().for_each(|l| l.fill(0.0));
        self.write = 0;
        self.phases = [0.0; 2];
        self.high_pass.iter_mut().for_each(Biquad::reset);
        self.low_pass.iter_mut().for_each(Biquad::reset);
    }

    /// Hoechstens die Rate vom Bau, denn dafuer reichen die Leitungen. Loescht das Echo.
    fn set_sample_rate(&mut self, sr: f32) {
        if !(sr.is_finite() && sr >= 8_000.0) {
            return;
        }
        let sr = sr.min(self.max_sample_rate);
        self.sample_rate = sr;
        self.slew = f64::from(coef(SLEW_SECS, sr));
        self.inertia = f64::from(coef(INERTIA_SECS, sr));
        for r in self.ramps() {
            *r = Ramp::new(r.target(), ramp_len(GLIDE_SECS, sr));
        }
        self.high = Sweep::new(self.values[2], sr);
        self.low = Sweep::new(self.values[3], sr);
        for f in self.high_pass.iter_mut().chain(&mut self.low_pass) {
            f.set_sample_rate(sr);
        }
        self.primed = false;
        self.apply();
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let len = self.lines[0].len();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let input = [*l, *r].map(|x| sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT));
            let delay = self.next_delay();
            let (high, low) = (self.high.tick(), self.low.tick());
            self.tune(high, low);
            let mut echo = [0.0; 2];
            for ((e, line), (hp, lp)) in echo
                .iter_mut()
                .zip(&self.lines)
                .zip(self.high_pass.iter_mut().zip(&mut self.low_pass))
            {
                *e = lp.process_sample(hp.process_sample(read(line, self.write, delay)));
            }

            let feedback = self.feedback.tick();
            let cross = self.cross.tick();
            let (drive, knee) = (self.drive.tick(), self.knee.tick());
            let mono = 0.5 * (input[0] + input[1]);
            // Ohne Ping Pong jede Seite fuer sich, mit Ping Pong Mono links und getauscht.
            let fresh = [mono, 0.0];
            let swapped = [echo[1], echo[0]];
            for (i, line) in self.lines.iter_mut().enumerate() {
                let blend = |a: &[f32; 2], b: &[f32; 2]| {
                    let (a, b) = (a.get(i).unwrap_or(&0.0), b.get(i).unwrap_or(&0.0));
                    a + (b - a) * cross
                };
                let v = blend(&input, &fresh) + blend(&echo, &swapped) * feedback;
                if let Some(slot) = line.get_mut(self.write) {
                    *slot = sanitize(tape(v, drive, knee));
                }
            }
            self.write += 1;
            if self.write >= len {
                self.write = 0;
            }

            let (dry, wet) = (self.dry.tick(), self.wet.tick());
            *l = sanitize(input[0] * dry + echo[0] * wet);
            *r = sanitize(input[1] * dry + echo[1] * wet);
        }
    }
}

impl RackEffect for TapeEcho {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if let (Some(p), Some(slot)) = (PARAMS.get(index), self.values.get_mut(index))
            && let Some(value) = p.accept(value)
        {
            *slot = value;
            self.apply();
        }
    }

    /// Die laengere von alter und neuer Zeit, solange die Lesestelle noch gleitet.
    fn silent_gap_ms(&self) -> f32 {
        self.delay.max(self.target) as f32 * 1_000.0 / self.sample_rate + SPARE_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{
        SR, max_step, noise, power_at, rms, run_with_change, sine, to_db, turn_click,
    };

    fn build(values: [f32; PARAMS.len()]) -> TapeEcho {
        let mut fx = TapeEcho::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Nur Echo, Filter offen, ohne Gleichlauf und Saettigung.
    fn plain(time: f32, feedback: f32) -> [f32; PARAMS.len()] {
        [time, feedback, 20.0, 18_000.0, 0.0, 0.0, 0.0, 1.0]
    }

    /// Kurzer Ton mit 1 kHz, danach Stille.
    fn blip(len: usize) -> Vec<f32> {
        let mut x: Vec<f32> = sine(1_000.0, 480).iter().map(|v| v * 0.5).collect();
        x.resize(len, 0.0);
        x
    }

    fn run(values: [f32; PARAMS.len()], l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (l.to_vec(), r.to_vec());
        build(values).process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(TapeEcho::new(sr)));
    }

    #[test]
    fn mix_zero_is_the_dry_signal() {
        let input = noise(9_600, 1);
        let mut values = PARAMS.map(|p| p.default);
        values[7] = 0.0;
        assert_eq!(run(values, &input, &input).0, input);
    }

    #[test]
    fn echoes_arrive_at_the_set_time_and_fall_by_the_feedback() {
        let x = blip(24_000);
        let (l, _) = run(plain(100.0, 0.5), &x, &x);
        assert!(rms(&l[..4_700]) < 1e-6);
        let echo = |n: usize| rms(&l[n * 4_800..n * 4_800 + 600]);
        assert!((to_db(echo(1) / rms(&x[..600]))).abs() < 0.3);
        assert!((to_db(echo(2) / echo(1)) + 6.0).abs() < 0.3);
        assert!((to_db(echo(3) / echo(2)) + 6.0).abs() < 0.3);
    }

    #[test]
    fn the_longest_time_fits_into_its_line_and_the_silent_gap() {
        let x = blip(100_000);
        let (l, _) = run(plain(2_000.0, 0.0), &x, &x);
        let first = l.iter().position(|v| v.abs() > 0.01).unwrap();
        assert!((96_000..96_010).contains(&first), "{first}");
        let gap = build(plain(2_000.0, 0.0)).silent_gap_ms();
        assert!((2_000.0..2_010.0).contains(&gap), "{gap}");
    }

    #[test]
    fn high_feedback_oscillates_but_stays_bounded() {
        for saturation in [0.0, 1.0] {
            let mut values = plain(50.0, 1.2);
            (values[2], values[3], values[5]) = (120.0, 5_000.0, saturation);
            let mut fx = build(values);
            let (mut l, mut r) = (blip(96_000), blip(96_000));
            fx.process(&mut l, &mut r);
            let (mut l, mut r) = (vec![0.0; 96_000], vec![0.0; 96_000]);
            fx.process(&mut l, &mut r);
            let peak = l.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(rms(&l[48_000..]) > 0.1, "{}", rms(&l[48_000..]));
            assert!(peak < 2.0, "{peak}");
        }
    }

    #[test]
    fn repeats_lose_highs_and_lows() {
        let mut values = plain(100.0, 0.9);
        (values[2], values[3]) = (300.0, 3_000.0);
        let loss = |freq: f32| {
            let mut x = sine(freq, 2_400);
            x.resize(24_000, 0.0);
            let (l, _) = run(values, &x, &x);
            to_db(rms(&l[14_400..16_800]) / rms(&l[4_800..7_200]))
        };
        let middle = loss(1_000.0);
        assert!(loss(100.0) < middle - 12.0 && loss(9_000.0) < middle - 12.0);
    }

    #[test]
    fn ping_pong_alternates_the_sides() {
        let x = blip(24_000);
        let mut values = plain(100.0, 0.7);
        values[6] = 1.0;
        let (l, r) = run(values, &x, &x);
        let part = |x: &[f32], n: usize| rms(&x[n * 4_800..n * 4_800 + 600]);
        assert!(part(&l, 1) > 0.1 && part(&r, 1) < 1e-4);
        assert!(part(&r, 2) > 0.05 && part(&l, 2) < 1e-3);
        assert!(part(&l, 3) > 0.03 && part(&r, 3) < 1e-2);
    }

    #[test]
    fn saturation_adds_odd_harmonics_to_the_echo() {
        let third = |saturation: f32| {
            let mut values = plain(20.0, 0.0);
            values[5] = saturation;
            let x: Vec<f32> = sine(500.0, 24_000).iter().map(|v| v * 0.6).collect();
            let (l, _) = run(values, &x, &x);
            let l = &l[12_000..];
            to_db((power_at(l, 1_500.0) / power_at(l, 500.0)).sqrt())
        };
        assert!(third(0.0) < -70.0, "{}", third(0.0));
        assert!(third(1.0) > -25.0, "{}", third(1.0));
    }

    #[test]
    fn wow_bends_the_pitch_by_about_one_percent() {
        let mut values = plain(200.0, 0.0);
        values[4] = 1.0;
        let x = sine(1_000.0, 96_000);
        let (l, _) = run(values, &x, &x);
        // Tonhoehe aus den Nulldurchgaengen von je 100 ms.
        let pitch: Vec<f32> = l[14_400..]
            .chunks(4_800)
            .map(|c| {
                let zero: Vec<f32> = c
                    .windows(2)
                    .enumerate()
                    .filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0)
                    .map(|(i, w)| i as f32 - w[0] / (w[1] - w[0]))
                    .collect();
                let span = zero.last().unwrap() - zero.first().unwrap();
                SR * (zero.len() - 1) as f32 / span
            })
            .collect();
        let hi = pitch.iter().copied().fold(0.0, f32::max);
        let lo = pitch.iter().copied().fold(f32::MAX, f32::min);
        assert!((1_003.0..1_015.0).contains(&hi), "{hi}");
        assert!((985.0..997.0).contains(&lo), "{lo}");
    }

    #[test]
    fn defaults_keep_the_level() {
        let input: Vec<f32> = noise(96_000, 4).iter().map(|v| v * 0.3).collect();
        let (l, _) = run(PARAMS.map(|p| p.default), &input, &input);
        let change = to_db(rms(&l[48_000..]) / rms(&input[48_000..]));
        assert!((0.0..3.0).contains(&change), "{change}");
    }

    #[test]
    fn changes_do_not_click() {
        let input: Vec<f32> = sine(100.0, 48_000).iter().map(|v| v * 0.5).collect();
        let out = run_with_change(&mut build(plain(100.0, 0.3)), &input, 20_000, |fx| {
            fx.set_param(0, 300.0);
            fx.set_param(5, 1.0);
            fx.set_param(6, 1.0);
            fx.set_param(7, 0.5);
        });
        assert!(max_step(&out) < 0.03, "{}", max_step(&out));
    }

    #[test]
    fn the_curve_keeps_quiet_echoes_and_costs_loud_ones_little_by_default() {
        let loss = |saturation: f32, amp: f32| {
            let mut values = plain(20.0, 0.0);
            values[5] = saturation;
            let x: Vec<f32> = sine(500.0, 9_600).iter().map(|v| v * amp).collect();
            to_db(rms(&run(values, &x, &x).0[4_800..]) / rms(&x[4_800..]))
        };
        for saturation in [0.0, 0.3] {
            assert!(
                loss(saturation, 0.4).abs() < 0.01,
                "{}",
                loss(saturation, 0.4)
            );
        }
        assert!(loss(0.3, 0.9) > -1.2, "{}", loss(0.3, 0.9));
        // Voll aufgedreht liegt die Grenze bei einem Drittel.
        assert!((tape(100.0, 3.0, 0.0) - 1.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn a_new_time_is_reached_exactly_at_every_sample_rate() {
        for sr in [48_000.0, 192_000.0] {
            for (from, to) in [(300.0, 500.0), (500.0, 300.0)] {
                let mut fx = TapeEcho::new(sr);
                for (i, v) in plain(from, 0.0).into_iter().enumerate() {
                    fx.set_param(i, v);
                }
                let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
                fx.process(&mut l, &mut r);
                fx.set_param(0, to);
                let (mut l, mut r) = (
                    vec![0.0; (sr * 2.0) as usize],
                    vec![0.0; (sr * 2.0) as usize],
                );
                fx.process(&mut l, &mut r);
                let off = (fx.delay - fx.target).abs();
                assert!(
                    off == 0.0,
                    "{sr} Hz, {from} auf {to} ms: {off} Samples daneben"
                );
            }
        }
    }

    #[test]
    fn moving_the_filters_does_not_burst() {
        for freq in [50.0, 100.0, 440.0, 1_000.0] {
            for (knob, from, to) in [
                (2, 2_000.0, 20.0),
                (2, 20.0, 2_000.0),
                (3, 500.0, 18_000.0),
                (3, 18_000.0, 500.0),
            ] {
                let mut fx = build(plain(20.0, 0.0));
                fx.set_param(knob, from);
                let input: Vec<f32> = sine(freq, 24_000).iter().map(|v| v * 0.3).collect();
                let out = run_with_change(&mut fx, &input, 9_600, |fx| fx.set_param(knob, to));
                let peak = out[9_600..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(
                    peak < 0.36,
                    "{freq} Hz, Regler {knob} {from} auf {to}: {peak}"
                );
            }
        }
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        // Kurze Zeit, damit beim Drehen schon Echos klingen.
        crate::rack::checks::turn_every_knob(|| {
            let mut fx = TapeEcho::new(SR);
            fx.set_param(0, 20.0);
            Box::new(fx)
        });
    }

    #[test]
    fn turning_the_time_quickly_does_not_click() {
        for hz in [41.3, 223.7, 501.9] {
            let set = |fx: &mut TapeEcho, t: f32| fx.set_param(0, 20.0 * 25f32.powf(t));
            let click = turn_click(|| build(plain(20.0, 0.7)), set, hz);
            assert!(click < 1.0, "{hz} Hz: {click}");
        }
    }
}
