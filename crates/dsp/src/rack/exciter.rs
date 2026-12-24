//! Obertoene fuer die Hoehen und auf Wunsch fuer die Mitten.
//!
//! Verfahren: Ein Hochpass an der eingestellten Frequenz liefert das Band der Hoehen, darunter
//! ein Bandpass ueber zwei Oktaven das Band der Mitten. Jedes Band wird durch seine Huellkurve
//! geteilt, geht durch ein quadratisches (gerade Obertoene) und ein kubisches Polynom (ungerade
//! Obertoene) und bekommt seinen Pegel zurueck. Der Klang haengt so nicht von der Lautstaerke
//! ab. Ein Hochpass nimmt Gleichanteil und Differenztoene heraus, dann kommt das Ergebnis zum
//! unveraenderten Eingang dazu. Das Trockensignal hat deshalb weder Latenz noch Phasendrehung.
//!
//! Spiegelungen: Ein Polynom dritten Grades macht aus f hoechstens 3 f. Unter 88,2 kHz
//! laeuft die Kennlinie mit doppelter Rate zwischen einem Tiefpass 8. Ordnung (Mitten: 4.) und
//! einem 12. Ordnung.
//! Der Tiefpass davor liegt bei 13 kHz: Obertoene hoeherer Toene waeren ohnehin nicht zu hoeren,
//! ihre Spiegelbilder schon. Die Tests messen mit Toenen bis 20 kHz bei 44,1 und 48 kHz jede
//! Spiegelung bis 18 kHz mehr als 50 dB unter dem Ton, der sie ausloest. Knapp unter der halben
//! Abtastrate bleiben Reste. Ab 88,2 kHz ist Platz genug ohne.

use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef, ramp_len};

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 6] = [
    Param::log("Frequenz", (1_500.0, 12_000.0), 4_000.0, Unit::Hz),
    Param::percent("Höhen", 0.4),
    Param::percent("Mitten", 0.0),
    // 0 nur gerade, 1 nur ungerade Obertoene.
    Param::percent("Farbe", 0.4),
    Param::percent("Mix", 1.0),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

const GLIDE_SECS: f32 = 0.02;
/// Guete der Stufen von Butterworth Filtern 8. und 12. Ordnung.
const BUTTER8_Q: [f32; 4] = [0.5098, 0.6013, 0.9000, 2.5629];
const BUTTER12_Q: [f32; 6] = [0.5043, 0.5412, 0.6302, 0.8213, 1.3066, 3.8306];
/// Vierter Ordnung reicht den Mitten: unter 12 kHz landen die Produkte mit den Spiegelbildern auf
/// echten Obertoenen oder ueber 24 kHz, wo das Filter danach sie nimmt.
const BUTTER4_Q: [f32; 2] = [0.541_2, 1.306_6];
const BUTTER2_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Grenzfrequenz der Filter fuer die doppelte Rate, relativ zur einfachen.
const OS_CUTOFF: f32 = 0.41;
/// Grenzfrequenz des Tiefpasses vor der Kennlinie in Hz.
const SHAPE_HZ: f32 = 13_000.0;
/// Ab dieser Abtastrate laeuft die Kennlinie ohne doppelte Rate.
const FAST_SR: f32 = 88_000.0;
const INPUT_LIMIT: f32 = 1_000.0;
/// Rueckstellzeit der Spitzen Huellkurve und Zeit ihrer Glaettung in Sekunden. Kuerzer geglaettet
/// hoert man bei Toenen um 12 kHz, wie ungleich die Samples ihre Spitzen treffen.
const RELEASE_SECS: f32 = 0.04;
const SMOOTH_SECS: f32 = 0.002;
/// Luft zwischen Huellkurve und Spitze, damit die Teilung im Dauerton glatt bleibt.
const HEADROOM: f32 = 1.05;
/// Anteil der Obertoene bei voller Menge.
const STRENGTH: f32 = 0.8;

/// Erzeugt Obertoene eines Bandes, mit eigener Huellkurve.
struct Shaper {
    up: Vec<Biquad>,
    peak: f32,
    smooth: f32,
}

impl Shaper {
    fn new(sr: f32, qs: &[f32]) -> Self {
        Self {
            up: qs
                .iter()
                .map(|q| Biquad::new(sr * 2.0, FilterKind::LowPass, SHAPE_HZ, *q, 0.0))
                .collect(),
            peak: 0.0,
            smooth: 0.0,
        }
    }

    fn reset(&mut self) {
        self.up.iter_mut().for_each(Biquad::reset);
        (self.peak, self.smooth) = (0.0, 0.0);
    }

    fn follow(&mut self, x: f32, release: f32, smooth: f32) {
        self.peak = flush_denormal(x.abs().max(self.peak * release));
        self.smooth = flush_denormal(self.smooth + (self.peak - self.smooth) * smooth);
    }

    /// Gerade und ungerade Obertoene von `x`, gemischt nach `color`.
    fn shape(&self, x: f32, color: f32) -> f32 {
        let size = (self.smooth * HEADROOM).max(x.abs());
        if size < 1e-9 {
            return 0.0;
        }
        // Der Betrag ist nie groesser als 1.
        let n = x / size;
        let even = 2.0 * n * n;
        let odd = (4.0 * n * n - 3.0) * n;
        size * (even + (odd - even) * color)
    }
}

/// Zustand eines Kanals.
struct Channel {
    high: [Biquad; 2],
    mid: [Biquad; 2],
    shapers: [Shaper; 2],
    down: [Biquad; 6],
    clean: Biquad,
}

impl Channel {
    fn new(sr: f32, freq: f32) -> Self {
        let filter = |kind, freq| Biquad::new(sr, kind, freq, BUTTER2_Q, 0.0);
        Self {
            high: [0, 1].map(|_| filter(FilterKind::HighPass, freq)),
            mid: [
                filter(FilterKind::HighPass, freq * 0.25),
                filter(FilterKind::LowPass, freq),
            ],
            shapers: [Shaper::new(sr, &BUTTER8_Q), Shaper::new(sr, &BUTTER4_Q)],
            down: BUTTER12_Q
                .map(|q| Biquad::new(sr * 2.0, FilterKind::LowPass, sr * OS_CUTOFF, q, 0.0)),
            clean: filter(FilterKind::HighPass, freq * 0.25),
        }
    }

    /// Filter, die der Frequenz folgen.
    fn tuned(&mut self) -> impl Iterator<Item = &mut Biquad> {
        self.high
            .iter_mut()
            .chain(self.mid.iter_mut())
            .chain(std::iter::once(&mut self.clean))
    }

    fn reset(&mut self) {
        self.tuned().for_each(Biquad::reset);
        self.down.iter_mut().for_each(Biquad::reset);
        self.shapers.iter_mut().for_each(Shaper::reset);
    }
}

/// Stellung der Regler fuer ein Sample.
struct Frame {
    amounts: [f32; 2],
    color: f32,
    release: f32,
    smooth: f32,
    oversample: bool,
}

impl Channel {
    /// Die Obertoene zu einem Eingangswert.
    fn tick(&mut self, x: f32, f: &Frame) -> f32 {
        let high = self.high.iter_mut().fold(x, |v, b| b.process_sample(v));
        let mid = self.mid.iter_mut().fold(x, |v, b| b.process_sample(v));
        let mut made = [0.0; 2];
        for ((shaper, band), amount) in self.shapers.iter_mut().zip([high, mid]).zip(f.amounts) {
            if amount == 0.0 {
                // Aus: das Filter beginnt beim Einschalten bei 0, die Menge ebenfalls.
                shaper.reset();
            } else if f.oversample {
                // Nullen einfuegen (Faktor 2 gleicht den Pegel aus), filtern, formen.
                for (input, sum) in [2.0 * band, 0.0].into_iter().zip(&mut made) {
                    let v = shaper.up.iter_mut().fold(input, |v, b| b.process_sample(v));
                    shaper.follow(v, f.release, f.smooth);
                    *sum += amount * shaper.shape(v, f.color);
                }
            } else {
                shaper.follow(band, f.release, f.smooth);
                made[0] += amount * shaper.shape(band, f.color);
            }
        }
        let wet = if f.oversample {
            let mut keep = 0.0;
            for (i, v) in made.into_iter().enumerate() {
                let y = self.down.iter_mut().fold(v, |v, b| b.process_sample(v));
                if i == 0 {
                    keep = y;
                }
            }
            keep
        } else {
            made[0]
        };
        self.clean.process_sample(wet)
    }
}

/// Exciter fuer Hoehen und Mitten.
pub struct Exciter {
    values: [f32; PARAMS.len()],
    primed: bool,
    oversample: bool,
    release: f32,
    smooth: f32,
    high: Ramp,
    mid: Ramp,
    color: Ramp,
    mix: Ramp,
    output: Ramp,
    channels: [Channel; 2],
}

impl Exciter {
    /// Baut den Effekt mit den Vorgaben der Tabelle.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let values = PARAMS.map(|p| p.default);
        let ramp = Ramp::new(0.0, ramp_len(GLIDE_SECS, sample_rate));
        let mut fx = Self {
            values,
            primed: false,
            oversample: sample_rate < FAST_SR,
            release: 1.0 - coef(RELEASE_SECS, sample_rate),
            smooth: coef(SMOOTH_SECS, sample_rate),
            high: ramp,
            mid: ramp,
            color: ramp,
            mix: ramp,
            output: ramp,
            channels: [0, 1].map(|_| Channel::new(sample_rate, values[0])),
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [freq, high, mid, color, mix, output] = self.values;
        self.high.set_target(high * STRENGTH);
        self.mid.set_target(mid * STRENGTH);
        self.color.set_target(color);
        self.mix.set_target(mix);
        self.output.set_target(10.0f32.powf(output / 20.0));
        for ch in &mut self.channels {
            for (f, scale) in ch.tuned().zip([1.0, 1.0, 0.25, 1.0, 0.25]) {
                f.set_params(freq * scale, BUTTER2_Q, 0.0);
            }
        }
        if !self.primed {
            self.snap();
        }
    }

    fn snap(&mut self) {
        for r in [
            &mut self.high,
            &mut self.mid,
            &mut self.color,
            &mut self.mix,
            &mut self.output,
        ] {
            r.snap();
        }
        for ch in &mut self.channels {
            ch.tuned().for_each(Biquad::snap);
        }
    }
}

impl Effect for Exciter {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.channels.iter_mut().for_each(Channel::reset);
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if sr.is_finite() && sr >= 8_000.0 {
            let values = self.values;
            *self = Self::new(sr);
            self.values = values;
            self.apply();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let frame = Frame {
                amounts: [self.high.tick(), self.mid.tick()],
                color: self.color.tick(),
                release: self.release,
                smooth: self.smooth,
                oversample: self.oversample,
            };
            let mix = self.mix.tick();
            let output = self.output.tick();
            for (ch, io) in self.channels.iter_mut().zip([l, r]) {
                let x = sanitize(*io).clamp(-INPUT_LIMIT, INPUT_LIMIT);
                *io = sanitize((x + ch.tick(x, &frame) * mix) * output);
            }
        }
    }
}

impl RackEffect for Exciter {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> Exciter {
        let mut fx = Exciter::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Letzte 0,5 s des Ausgangs, gerade Frequenzen gehen darin auf.
    fn settled(values: [f32; PARAMS.len()], input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        build(values).process(&mut l, &mut r);
        l.split_off(l.len() - 24_000)
    }

    /// Pegel von `freq` in dB, 0 dB ist ein Sinus mit Amplitude 1.
    fn level(x: &[f32], freq: f32) -> f32 {
        to_db((4.0 * power_at(x, freq)).sqrt())
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Exciter::new(sr)));
    }

    #[test]
    fn without_amount_or_mix_nothing_changes() {
        let input = noise(9_600, 1);
        for values in [
            [4_000.0, 0.0, 0.0, 0.5, 1.0, 0.0],
            [4_000.0, 1.0, 1.0, 0.5, 0.0, 0.0],
        ] {
            let (mut l, mut r) = (input.clone(), input.clone());
            build(values).process(&mut l, &mut r);
            assert_eq!(l, input);
        }
    }

    #[test]
    fn color_chooses_even_or_odd_harmonics() {
        let input = sine(5_000.0, 36_000);
        let even = settled([3_000.0, 1.0, 0.0, 0.0, 1.0, 0.0], &input);
        let odd = settled([3_000.0, 1.0, 0.0, 1.0, 1.0, 0.0], &input);
        assert!(level(&even, 10_000.0) > -8.0, "{}", level(&even, 10_000.0));
        assert!(level(&even, 15_000.0) < -45.0, "{}", level(&even, 15_000.0));
        assert!(level(&odd, 15_000.0) > -8.0, "{}", level(&odd, 15_000.0));
        assert!(level(&odd, 10_000.0) < -45.0, "{}", level(&odd, 10_000.0));
    }

    #[test]
    fn mids_only_act_when_chosen() {
        let input = sine(2_000.0, 36_000);
        let off = settled([4_000.0, 0.0, 0.0, 0.0, 1.0, 0.0], &input);
        let on = settled([4_000.0, 0.0, 1.0, 0.0, 1.0, 0.0], &input);
        assert!(level(&off, 4_000.0) < -90.0);
        assert!(level(&on, 4_000.0) > -10.0, "{}", level(&on, 4_000.0));
    }

    #[test]
    fn aliases_stay_far_below_the_tone() {
        for (corner, freq, color) in [
            (1_500.0, 10_000.0, 1.0),
            (1_500.0, 12_500.0, 1.0),
            (1_500.0, 15_000.0, 1.0),
            (1_500.0, 14_000.0, 0.0),
            (12_000.0, 9_000.0, 1.0),
            (12_000.0, 11_000.0, 0.0),
        ] {
            let out = settled([corner, 1.0, 1.0, color, 1.0, 0.0], &sine(freq, 36_000));
            // Alles, was unter 20 kHz nicht der Ton oder sein echter Oberton ist.
            for bin in 1..100 {
                let f = bin as f32 * 200.0;
                if (f - freq).abs() > 1.0 && (f - 2.0 * freq).abs() > 1.0 {
                    assert!(level(&out, f) < -50.0, "{freq}: {f} Hz {}", level(&out, f));
                }
            }
        }
    }

    #[test]
    fn harmonics_follow_the_input_level() {
        let values = [3_000.0, 1.0, 0.0, 0.0, 1.0, 0.0];
        let quiet: Vec<f32> = sine(5_000.0, 36_000).iter().map(|v| v * 0.01).collect();
        let loud = level(&settled(values, &sine(5_000.0, 36_000)), 10_000.0);
        assert!((loud - level(&settled(values, &quiet), 10_000.0) - 40.0).abs() < 0.2);
    }

    #[test]
    fn defaults_brighten_but_keep_the_level() {
        let input = noise(36_000, 3);
        let out = settled(PARAMS.map(|p| p.default), &input);
        let change = to_db(rms(&out) / rms(&input));
        assert!(change > 0.0 && change < 3.0, "{change}");
    }

    #[test]
    fn changes_glide() {
        let input = sine(200.0, 9_600);
        let out = run_with_change(
            &mut build([1_500.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
            &input,
            4_860,
            |fx| {
                fx.set_param(1, 1.0);
                fx.set_param(2, 1.0);
                fx.set_param(5, -6.0);
            },
        );
        assert!(max_step(&out) < 0.04, "{}", max_step(&out));
    }

    #[test]
    fn very_high_tones_do_not_fold_back_either() {
        // Bis 18 kHz, darueber hoert kaum jemand die Reste knapp unter der halben Abtastrate.
        for sr in [44_100.0, 48_000.0] {
            for (freq, color) in [
                (12_100.0, 0.0),
                (15_000.0, 1.0),
                (17_000.0, 0.0),
                (18_000.0, 0.4),
                (19_000.0, 1.0),
                (20_000.0, 0.0),
                (20_000.0, 1.0),
            ] {
                let mut fx = Exciter::new(sr);
                for (i, v) in [1_500.0, 1.0, 1.0, color].into_iter().enumerate() {
                    fx.set_param(i, v);
                }
                let turn = std::f64::consts::TAU / f64::from(sr);
                let len = sr as usize / 2;
                let mut l: Vec<f32> = (0..len)
                    .map(|i| (turn * freq * i as f64).sin() as f32)
                    .collect();
                let mut r = l.clone();
                fx.process(&mut l, &mut r);
                // 0,2 s enthalten jedes Vielfache von 100 Hz ganz.
                let part = &l[len - sr as usize / 5..];
                for bin in 1..=180 {
                    let f = f64::from(bin) * 100.0;
                    if (f - freq).abs() < 1.0 {
                        continue;
                    }
                    // `power_at` rechnet mit 48 kHz, deshalb die Frequenz umrechnen.
                    let level = level(part, (f * 48_000.0 / f64::from(sr)) as f32);
                    assert!(
                        level < -50.0,
                        "{sr}: {freq} Hz ergibt {f} Hz mit {level} dB"
                    );
                }
            }
        }
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        crate::rack::imager::turn_every_knob(|| Box::new(Exciter::new(SR)));
    }
}
