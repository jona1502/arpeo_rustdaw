//! Hallplatte: dichter, sofort einsetzender Nachhall ohne einzelne erste Echos.
//!
//! Verfahren: Je Kanal ein Hochpass, die Vorverzoegerung und vier Allpaesse in Reihe, die jeden
//! Impuls verschmieren. Dahinter ein Netz aus acht Verzoegerungsleitungen, deren Ausgaenge eine
//! orthogonale Matrix (Hadamard) auf alle Eingaenge verteilt. Die Matrix selbst verliert keine
//! Energie, das Abklingen bestimmt allein die Daempfung je Leitung.
//!
//! Abklingzeit: Jede Leitung verliert je Durchlauf genau so viel, wie zu ihrer Laenge gehoert
//! (60 dB nach der eingestellten Zeit). Ein Tiefpass erster Ordnung in jeder Leitung verkuerzt
//! die Hoehen, seine Lage folgt aus der gewuenschten Zeit bei 6 kHz: ohne Daempfung dieselbe wie
//! in den Tiefen, bei voller Daempfung noch 15 Prozent davon.
//!
//! Vier Leitungen wandern langsam um Bruchteile einer Millisekunde, damit kein Eigenton
//! stehen bleibt. Der Pegel des Halls ist auf die Abklingzeit bezogen, eine laengere Zeit macht
//! Dauertoene nicht lauter.
//!
//! Mix: Bis zur Haelfte bleibt das Trockensignal voll, danach sinkt es.

use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef, ramp_len};
use std::f32::consts::TAU;

const MAX_PREDELAY_MS: f32 = 200.0;

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 6] = [
    Param::log("Abklingen", (300.0, 10_000.0), 1_800.0, Unit::Ms),
    Param::linear("Vorverz.", (0.0, MAX_PREDELAY_MS), 10.0, Unit::Ms),
    Param::percent("Dämpfung", 0.4),
    Param::log("Hochpass", (20.0, 1_000.0), 120.0, Unit::Hz),
    Param::percent("Breite", 1.0),
    Param::percent("Mix", 0.25),
];

const GLIDE_SECS: f32 = 0.02;
const BUTTER2_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
const INPUT_LIMIT: f32 = 1_000.0;
const LINES: usize = 8;
/// Laengen der Leitungen in ms, ohne gemeinsame Teiler.
const LINE_MS: [f32; LINES] = [13.7, 17.3, 19.9, 23.3, 27.7, 31.9, 36.1, 41.3];
/// Laengen der Allpaesse je Kanal in ms und ihre Rueckkopplung.
const DIFFUSER_MS: [[f32; 4]; 2] = [[2.9, 4.3, 7.1, 10.3], [3.1, 4.7, 6.7, 10.9]];
const DIFFUSION: f32 = 0.65;
/// Vorzeichen der Leitungen im linken und rechten Ausgang, zueinander orthogonal.
const OUT_L: [f32; LINES] = [1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0];
const OUT_R: [f32; LINES] = [1.0, -1.0, 1.0, -1.0, -1.0, 1.0, -1.0, 1.0];
/// Bewegung der ersten vier Leitungen: Weg in ms und Frequenzen in Hz.
const SWAY_MS: f32 = 0.15;
const SWAY_HZ: [f32; 4] = [0.53, 0.67, 0.79, 0.91];
/// Bei dieser Frequenz gilt die verkuerzte Abklingzeit, und um so viel verkuerzt volle Daempfung.
const DAMP_HZ: f32 = 6_000.0;
const DAMP_RANGE: f32 = 0.85;
/// Pegel des Halls gegen ein dauerndes Rauschen am Eingang.
const WET_LEVEL: f32 = 0.8;
/// Zeit in ms, die Allpaesse und laengste Leitung eine Pause verlaengern.
const NETWORK_MS: f32 = 90.0;

fn samples(ms: f32, sr: f32) -> usize {
    ((ms * 0.001 * sr).round() as usize).max(1)
}

/// Ring mit fester Laenge, das naechste Feld ist das aelteste.
struct Ring {
    buf: Vec<f32>,
    pos: usize,
}

impl Ring {
    fn new(len: usize) -> Self {
        Self {
            buf: prefaulted_line(len.max(1)),
            pos: 0,
        }
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }

    fn write(&mut self, x: f32) {
        if let Some(slot) = self.buf.get_mut(self.pos) {
            *slot = x;
        }
        self.pos += 1;
        if self.pos >= self.buf.len() {
            self.pos = 0;
        }
    }

    /// Wert vor `back` Schritten, 1 ist der zuletzt geschriebene.
    fn get(&self, back: usize) -> f32 {
        let i = if back <= self.pos {
            self.pos - back
        } else {
            (self.pos + self.buf.len()).saturating_sub(back)
        };
        self.buf.get(i).copied().unwrap_or(0.0)
    }

    /// Wert zwischen den Samples mit kubischer Interpolation, `back` ab 2.
    fn between(&self, back: f32) -> f32 {
        let whole = back as usize;
        let t = back - whole as f32;
        let (y0, y1) = (self.get(whole.saturating_sub(1)), self.get(whole));
        let (y2, y3) = (self.get(whole + 1), self.get(whole + 2));
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + y1
    }
}

/// Mischt acht Werte mit der Hadamard Matrix, die Energie bleibt gleich.
fn mix_lines(v: &mut [f32; LINES]) {
    for half in [4, 2, 1] {
        for pair in v.chunks_mut(half * 2) {
            let (a, b) = pair.split_at_mut(half);
            for (x, y) in a.iter_mut().zip(b) {
                (*x, *y) = (*x + *y, *x - *y);
            }
        }
    }
    for x in v {
        // 1 durch Wurzel aus 8.
        *x = flush_denormal(*x * 0.353_553_4);
    }
}

/// Verlust je Leitung: Verstaerkung und Pol des Tiefpasses.
#[derive(Clone, Copy)]
struct Loss {
    gain: [f32; LINES],
    pole: [f32; LINES],
    /// Ausgleich des Pegels am Ausgang.
    level: f32,
}

impl Loss {
    fn new(decay_ms: f32, damping: f32, sr: f32) -> Self {
        let mut loss = Self {
            gain: [0.0; LINES],
            pole: [0.0; LINES],
            level: 0.0,
        };
        let high_ms = decay_ms * (1.0 - DAMP_RANGE * damping);
        let cos = (TAU * DAMP_HZ.min(sr * 0.4) / sr).cos();
        let mut kept = 0.0;
        for ((gain, pole), ms) in loss.gain.iter_mut().zip(&mut loss.pole).zip(LINE_MS) {
            *gain = 10.0f32.powf(-3.0 * ms / decay_ms);
            kept += *gain * *gain / LINES as f32;
            // Pol, bei dem der Tiefpass an der Bezugsfrequenz um `ratio` daempft.
            let ratio = 10.0f32.powf(-3.0 * ms * (1.0 / high_ms - 1.0 / decay_ms));
            let a = 1.0 - ratio * ratio;
            let b = 1.0 - ratio * ratio * cos;
            *pole = if a > 1e-6 {
                (b - (b * b - a * a).max(0.0).sqrt()) / a
            } else {
                0.0
            };
        }
        // Dauernd zugefuehrte Energie sammelt sich hinter der Daempfung zu kept / (1 - kept).
        loss.level = WET_LEVEL * ((1.0 - kept) / (kept * LINES as f32)).sqrt();
        loss
    }

    fn approach(&mut self, goal: &Self, k: f32) {
        for (v, t) in self.gain.iter_mut().zip(goal.gain) {
            *v += (t - *v) * k;
        }
        for (v, t) in self.pole.iter_mut().zip(goal.pole) {
            *v += (t - *v) * k;
        }
        self.level += (goal.level - self.level) * k;
    }
}

/// Hallplatte.
pub struct Plate {
    values: [f32; PARAMS.len()],
    sample_rate: f32,
    max_sample_rate: f32,
    primed: bool,
    cut: [Biquad; 2],
    predelay: [Ring; 2],
    /// Alte und neue Vorverzoegerung in Samples, dazwischen wird ueberblendet.
    taps: [usize; 2],
    fade: Ramp,
    diffusers: [[Ring; 4]; 2],
    lines: [Ring; LINES],
    lengths: [f32; LINES],
    filters: [f32; LINES],
    phases: [f32; 4],
    loss: Loss,
    goal: Loss,
    glide: f32,
    glide_left: u32,
    width: Ramp,
    dry: Ramp,
    wet: Ramp,
}

impl Plate {
    /// Baut den Effekt und legt alle Leitungen fuer `sample_rate` an.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 768_000.0)
        } else {
            48_000.0
        };
        let values = PARAMS.map(|p| p.default);
        let loss = Loss::new(values[0], values[2], sr);
        let ramp = Ramp::new(0.0, ramp_len(GLIDE_SECS, sr));
        let spare = samples(SWAY_MS, sr) + 4;
        let mut fx = Self {
            values,
            sample_rate: sr,
            max_sample_rate: sr,
            primed: false,
            cut: [0, 1].map(|_| Biquad::new(sr, FilterKind::HighPass, values[3], BUTTER2_Q, 0.0)),
            predelay: [0, 1].map(|_| Ring::new(samples(MAX_PREDELAY_MS, sr) + 1)),
            taps: [1; 2],
            fade: ramp,
            diffusers: DIFFUSER_MS.map(|row| row.map(|ms| Ring::new(samples(ms, sr)))),
            lines: LINE_MS.map(|ms| Ring::new(samples(ms, sr) + spare)),
            lengths: LINE_MS.map(|ms| samples(ms, sr) as f32),
            filters: [0.0; LINES],
            phases: [0.0, 0.25, 0.5, 0.75],
            loss,
            goal: loss,
            glide: coef(GLIDE_SECS, sr),
            glide_left: 0,
            width: ramp,
            dry: ramp,
            wet: ramp,
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [decay, _, damping, cut, width, mix] = self.values;
        self.goal = Loss::new(decay, damping, self.sample_rate);
        // Zehn Zeitkonstanten, danach steht der Wert genau auf dem Ziel.
        self.glide_left = ramp_len(GLIDE_SECS * 10.0, self.sample_rate);
        for f in &mut self.cut {
            f.set_params(cut, BUTTER2_Q, 0.0);
        }
        self.width.set_target(width);
        self.dry.set_target((2.0 - 2.0 * mix).min(1.0));
        self.wet.set_target((2.0 * mix).min(1.0));
        if !self.primed {
            self.snap();
        }
    }

    /// Gewuenschte Vorverzoegerung in Schritten seit dem Schreiben.
    fn wanted_tap(&self) -> usize {
        let samples = (self.values[1] * 0.001 * self.sample_rate).round() as usize;
        samples.min(self.predelay[0].buf.len().saturating_sub(1)) + 1
    }

    fn snap(&mut self) {
        self.loss = self.goal;
        self.glide_left = 0;
        self.taps = [self.wanted_tap(); 2];
        self.fade.set_target(1.0);
        for r in [
            &mut self.fade,
            &mut self.width,
            &mut self.dry,
            &mut self.wet,
        ] {
            r.snap();
        }
        self.cut.iter_mut().for_each(Biquad::snap);
    }

    fn step_controls(&mut self) {
        if self.glide_left > 0 {
            self.glide_left -= 1;
            if self.glide_left == 0 {
                self.loss = self.goal;
            } else {
                self.loss.approach(&self.goal, self.glide);
            }
        }
        // Eine neue Vorverzoegerung beginnt, sobald die letzte Ueberblendung fertig ist.
        let wanted = self.wanted_tap();
        if self.fade.is_settled() && wanted != self.taps[1] {
            self.taps = [self.taps[1], wanted];
            self.fade.set_target(0.0);
            self.fade.snap();
            self.fade.set_target(1.0);
        }
    }

    /// Ein Sample durch Hochpass, Vorverzoegerung und Allpaesse beider Kanaele.
    fn diffuse(&mut self, input: [f32; 2]) -> [f32; 2] {
        let fade = self.fade.tick();
        let [old, new] = self.taps;
        let mut out = [0.0; 2];
        for (((o, x), (cut, ring)), row) in out
            .iter_mut()
            .zip(input)
            .zip(self.cut.iter_mut().zip(&mut self.predelay))
            .zip(&mut self.diffusers)
        {
            ring.write(cut.process_sample(x));
            let mut v = ring.get(new);
            if fade < 1.0 {
                let before = ring.get(old);
                v = before + (v - before) * fade;
            }
            for ring in row {
                let held = ring.get(ring.buf.len());
                let inner = flush_denormal(v + held * DIFFUSION);
                ring.write(inner);
                v = held - inner * DIFFUSION;
            }
            *o = v;
        }
        out
    }

    /// Ein Umlauf des Netzes, liefert den Hall links und rechts.
    fn network(&mut self, input: [f32; 2]) -> [f32; 2] {
        let sway = SWAY_MS * 0.001 * self.sample_rate;
        let mut v = [0.0; LINES];
        for (i, ((v, line), length)) in v.iter_mut().zip(&self.lines).zip(self.lengths).enumerate()
        {
            *v = match (self.phases.get_mut(i), SWAY_HZ.get(i)) {
                (Some(phase), Some(hz)) => {
                    *phase += hz / self.sample_rate;
                    if *phase >= 1.0 {
                        *phase -= 1.0;
                    }
                    line.between(length + sway * (*phase * TAU).sin())
                }
                _ => line.get(length as usize),
            };
        }
        let Loss { gain, pole, level } = &self.loss;
        for (((v, state), gain), pole) in v.iter_mut().zip(&mut self.filters).zip(gain).zip(pole) {
            *state = flush_denormal(*v * gain * (1.0 - pole) + *state * pole);
            *v = *state;
        }
        let sum = |signs: [f32; LINES]| v.iter().zip(signs).map(|(a, b)| a * b).sum::<f32>();
        let out = [sum(OUT_L) * level, sum(OUT_R) * level];
        mix_lines(&mut v);
        for (i, (line, v)) in self.lines.iter_mut().zip(v).enumerate() {
            let fresh = if i % 2 == 0 { input[0] } else { input[1] };
            line.write(sanitize(v + fresh));
        }
        out
    }
}

impl Effect for Plate {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.cut.iter_mut().for_each(Biquad::reset);
        let rings = self.predelay.iter_mut().chain(&mut self.lines);
        rings
            .chain(self.diffusers.iter_mut().flatten())
            .for_each(Ring::clear);
        self.filters = [0.0; LINES];
        self.phases = [0.0, 0.25, 0.5, 0.75];
    }

    /// Hoechstens die Rate vom Bau, denn dafuer reichen die Leitungen. Unter ihr bleiben die
    /// Allpaesse in Samples gleich lang, das Netz und die Abklingzeit folgen der Rate.
    fn set_sample_rate(&mut self, sr: f32) {
        if !(sr.is_finite() && sr >= 8_000.0) {
            return;
        }
        let sr = sr.min(self.max_sample_rate);
        self.sample_rate = sr;
        self.lengths = LINE_MS.map(|ms| samples(ms, sr) as f32);
        self.glide = coef(GLIDE_SECS, sr);
        for r in [
            &mut self.fade,
            &mut self.width,
            &mut self.dry,
            &mut self.wet,
        ] {
            *r = Ramp::new(r.target(), ramp_len(GLIDE_SECS, sr));
        }
        self.cut.iter_mut().for_each(|f| f.set_sample_rate(sr));
        self.primed = false;
        self.apply();
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.step_controls();
            let input = [*l, *r].map(|x| sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT));
            let smeared = self.diffuse(input);
            let hall = self.network(smeared);
            let mid = 0.5 * (hall[0] + hall[1]);
            let side = 0.5 * (hall[0] - hall[1]) * self.width.tick();
            let (dry, wet) = (self.dry.tick(), self.wet.tick());
            *l = sanitize(input[0] * dry + (mid + side) * wet);
            *r = sanitize(input[1] * dry + (mid - side) * wet);
        }
    }
}

impl RackEffect for Plate {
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

    /// Die laengste Vorverzoegerung, die noch klingt, dazu die Laufzeit des Netzes. Die Fahne
    /// selbst hat danach keine Pause mehr.
    fn silent_gap_ms(&self) -> f32 {
        let tap = self.taps[0].max(self.taps[1]).max(self.wanted_tap());
        tap as f32 * 1_000.0 / self.sample_rate + NETWORK_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> Plate {
        let mut fx = Plate::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Antwort auf einen Impuls, nur Hall.
    fn impulse(decay: f32, predelay: f32, damping: f32, len: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; len], vec![0.0; len]);
        (l[0], r[0]) = (1.0, 1.0);
        build([decay, predelay, damping, 20.0, 1.0, 1.0]).process(&mut l, &mut r);
        (l, r)
    }

    /// Abklingzeit in Sekunden aus der Energie, die nach jedem Zeitpunkt noch kommt.
    fn decay_secs(x: &[f32]) -> f32 {
        let mut left: Vec<f64> = x.iter().map(|v| f64::from(*v).powi(2)).collect();
        for i in (0..left.len() - 1).rev() {
            left[i] += left[i + 1];
        }
        let at = |db: f64| {
            let goal = left[0] * 10f64.powf(db / 10.0);
            left.iter().position(|v| *v <= goal).unwrap() as f32
        };
        2.0 * (at(-35.0) - at(-5.0)) / SR
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Plate::new(sr)));
    }

    #[test]
    fn mix_zero_is_the_dry_signal() {
        let input = noise(9_600, 1);
        let mut values = PARAMS.map(|p| p.default);
        values[5] = 0.0;
        let (mut l, mut r) = (input.clone(), input.clone());
        build(values).process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn the_tail_decays_in_the_chosen_time() {
        for decay in [400.0, 800.0, 1_500.0] {
            let (l, _) = impulse(decay, 0.0, 0.0, (decay * 48.0) as usize);
            let measured = decay_secs(&l) * 1_000.0;
            assert!((measured / decay - 1.0).abs() < 0.1, "{decay}: {measured}");
        }
    }

    #[test]
    fn damping_shortens_the_highs_only() {
        let (l, _) = impulse(1_000.0, 0.0, 0.6, 48_000);
        let band = |freq: f32| {
            let mut f = Biquad::new(SR, FilterKind::BandPass, freq, 4.0, 0.0);
            decay_secs(&l.iter().map(|v| f.process_sample(*v)).collect::<Vec<_>>())
        };
        // Bei 6 kHz bleiben 1 - 0,85 * 0,6 = 49 Prozent der Zeit.
        let (low, high) = (band(300.0), band(6_000.0));
        assert!((low - 1.0).abs() < 0.15, "{low}");
        assert!((high - 0.49).abs() < 0.1, "{high}");
    }

    #[test]
    fn the_tail_is_dense_after_a_few_milliseconds() {
        // Anteil der Werte ausserhalb der Standardabweichung, bei dichtem Rauschen 0,317.
        let (l, _) = impulse(2_000.0, 0.0, 0.0, 24_000);
        for from in [3_840, 9_600, 19_200] {
            let part = &l[from..from + 960];
            let sigma = rms(part);
            let share = part.iter().filter(|v| v.abs() > sigma).count() as f32 / 960.0;
            assert!(share / 0.317 > 0.8, "ab {from}: {share}");
        }
    }

    #[test]
    fn predelay_shifts_the_onset_and_counts_as_silent_gap() {
        let onset = |ms: f32| {
            let (l, _) = impulse(1_000.0, ms, 0.0, 19_200);
            l.iter().position(|v| v.abs() > 1e-5).unwrap()
        };
        // Die Bewegung der Leitungen steht 150 ms spaeter etwas anders.
        assert!(onset(150.0).abs_diff(onset(0.0) + 7_200) <= 8);
        let fx = build([1_000.0, 150.0, 0.0, 20.0, 1.0, 1.0]);
        assert!(fx.silent_gap_ms() * 48.0 > onset(150.0) as f32);
    }

    #[test]
    fn width_goes_from_mono_to_independent_sides() {
        let (l, r) = impulse(1_000.0, 0.0, 0.0, 24_000);
        let product: f32 = l.iter().zip(&r).map(|(a, b)| a * b).sum();
        let similar = product / (rms(&l) * rms(&r) * 24_000.0);
        assert!(similar.abs() < 0.25, "{similar}");
        let mut fx = build([1_000.0, 0.0, 0.0, 20.0, 0.0, 1.0]);
        let (mut l, mut r) = (noise(9_600, 1), noise(9_600, 2));
        fx.process(&mut l, &mut r);
        assert_eq!(l, r);
    }

    #[test]
    fn the_high_pass_keeps_bass_out_of_the_tail() {
        let level = |cut: f32| {
            let (mut l, mut r) = (sine(60.0, 48_000), sine(60.0, 48_000));
            build([1_000.0, 0.0, 0.0, cut, 1.0, 1.0]).process(&mut l, &mut r);
            rms(&l[24_000..])
        };
        assert!(to_db(level(500.0) / level(20.0)) < -30.0);
    }

    #[test]
    fn the_wet_level_does_not_depend_on_the_decay() {
        let level = |decay: f32| {
            let (mut l, mut r) = (noise(72_000, 3), noise(72_000, 4));
            build([decay, 0.0, 0.0, 20.0, 1.0, 1.0]).process(&mut l, &mut r);
            rms(&l[48_000..])
        };
        let ratio = to_db(level(300.0) / level(1_500.0));
        assert!(ratio.abs() < 1.5, "{ratio}");
    }

    #[test]
    fn defaults_keep_the_level() {
        let input = noise(48_000, 5);
        let (mut l, mut r) = (input.clone(), noise(48_000, 6));
        Plate::new(SR).process(&mut l, &mut r);
        let change = to_db(rms(&l[24_000..]) / rms(&input[24_000..]));
        assert!((0.0..3.0).contains(&change), "{change}");
    }

    #[test]
    fn changes_do_not_click() {
        let input: Vec<f32> = sine(100.0, 48_000).iter().map(|v| v * 0.5).collect();
        let mut values = PARAMS.map(|p| p.default);
        values[5] = 0.5;
        let out = run_with_change(&mut build(values), &input, 24_000, |fx| {
            fx.set_param(0, 6_000.0);
            fx.set_param(1, 60.0);
            fx.set_param(2, 1.0);
            fx.set_param(4, 0.0);
            fx.set_param(5, 0.2);
        });
        assert!(max_step(&out) < 0.03, "{}", max_step(&out));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        crate::rack::imager::turn_every_knob(|| Box::new(Plate::new(SR)));
    }
}
