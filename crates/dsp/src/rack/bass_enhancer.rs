//! Bass durch Obertoene auf kleinen Lautsprechern hoerbar machen.
//!
//! Das Gehoer ergaenzt einen fehlenden Grundton aus seinen Obertoenen. Der Effekt nimmt das Band
//! unter der eingestellten Frequenz und erzeugt daraus die zweite bis fuenfte Harmonische.
//!
//! Verfahren: Tiefpass vierter Ordnung je Kanal, geteilt durch seine Spitzen Huellkurve, dann
//! Tschebyscheff Polynome. Aus einem Sinus mit Amplitude 1 machen sie genau die gewuenschten
//! Vielfachen. Weil vorher durch den Pegel geteilt und danach wieder mit ihm malgenommen wird,
//! haengt der Klang nicht von der Lautstaerke ab. Die hoechste Harmonische liegt unter
//! 1,3 kHz, Spiegelungen gibt es deshalb nicht. Ein Hochpass nimmt Gleichanteil und
//! Differenztoene wieder heraus.
//!
//! Subbass: Das Band der Monosumme wechselt bei jedem Nulldurchgang nach oben sein Vorzeichen
//! und schwingt damit halb so schnell, ein Tiefpass rundet es ab. Das passt fuer einzelne
//! Bassnoten. Bei Akkorden folgt der Subbass der Schwingung mit den Nulldurchgaengen.
//!
//! Der urspruengliche Bass wird zwischen dem Eingang und einem Hochpass zweiter Ordnung
//! ueberblendet, damit er auf kleinen Lautsprechern keinen Platz kostet.

use super::tape_echo::{Sweep, tune_now};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, ramp_len};

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 5] = [
    Param::log("Frequenz", (40.0, 250.0), 90.0, Unit::Hz),
    Param::percent("Obertöne", 0.4),
    Param::percent("Original", 1.0),
    Param::percent("Subbass", 0.0),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

const GLIDE_SECS: f32 = 0.02;
const BUTTER4_Q: [f32; 2] = [0.541_2, 1.306_6];
const BUTTER2_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Eingang wird begrenzt, damit nichts ueberlaeuft.
const INPUT_LIMIT: f32 = 1_000.0;
/// Rueckstellzeit der Spitzen Huellkurve in Sekunden, lang gegen eine Periode bei 30 Hz.
const ENVELOPE_SECS: f32 = 0.15;
/// Anteile der zweiten bis fuenften Harmonischen bei voller Menge.
const HARMONICS: [f32; 4] = [0.7, 0.6, 0.35, 0.25];
/// Der Tiefpass des Subbasses liegt bei diesem Anteil der Frequenz.
const SUB_CUTOFF: f32 = 0.6;

/// Zwei Biquads in Reihe, ein Butterworth Filter vierter Ordnung.
type Butter4 = [Biquad; 2];

fn butter4(sr: f32, kind: FilterKind, freq: f32) -> Butter4 {
    BUTTER4_Q.map(|q| Biquad::new(sr, kind, freq, q, 0.0))
}

fn tune(filter: &mut Butter4, freq: f32) {
    for (f, q) in filter.iter_mut().zip(BUTTER4_Q) {
        tune_now(f, freq, q);
    }
}

fn run(filter: &mut Butter4, x: f32) -> f32 {
    filter.iter_mut().fold(x, |v, f| f.process_sample(v))
}

/// Zustand eines Kanals.
struct Channel {
    band: Butter4,
    clean: Butter4,
    cut: Biquad,
    envelope: f32,
}

impl Channel {
    fn new(sr: f32, freq: f32) -> Self {
        Self {
            band: butter4(sr, FilterKind::LowPass, freq),
            clean: butter4(sr, FilterKind::HighPass, freq),
            cut: Biquad::new(sr, FilterKind::HighPass, freq, BUTTER2_Q, 0.0),
            envelope: 0.0,
        }
    }

    fn filters(&mut self) -> impl Iterator<Item = &mut Biquad> {
        self.band
            .iter_mut()
            .chain(self.clean.iter_mut())
            .chain(std::iter::once(&mut self.cut))
    }

    /// Obertoene des Bandwerts `x`.
    fn harmonics(&mut self, x: f32, release: f32) -> f32 {
        self.envelope = x.abs().max(self.envelope * release);
        let made = if self.envelope > 1e-9 {
            // Der Betrag ist nie groesser als 1, weil die Huellkurve sofort steigt.
            let n = x / self.envelope;
            let s = n * n;
            let [second, third, fourth, fifth] = HARMONICS;
            let even = second * (2.0 * s - 1.0) + fourth * ((8.0 * s - 8.0) * s + 1.0);
            let odd = third * (4.0 * s - 3.0) + fifth * ((16.0 * s - 20.0) * s + 5.0);
            self.envelope * (even + n * odd)
        } else {
            self.envelope = 0.0;
            0.0
        };
        run(&mut self.clean, made)
    }
}

/// Bass Verstaerker ueber Obertoene und Subbass.
pub struct BassEnhancer {
    values: [f32; PARAMS.len()],
    primed: bool,
    release: f32,
    freq: Sweep,
    amount: Ramp,
    original: Ramp,
    sub: Ramp,
    output: Ramp,
    channels: [Channel; 2],
    sub_low: Butter4,
    /// Vorzeichen des Subbasses und der letzte Bandwert.
    flip: f32,
    last: f32,
}

impl BassEnhancer {
    /// Baut den Effekt mit den Vorgaben der Tabelle.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let values = PARAMS.map(|p| p.default);
        let freq = values[0];
        let ramp = Ramp::new(0.0, ramp_len(GLIDE_SECS, sample_rate));
        let mut fx = Self {
            values,
            primed: false,
            release: (-1.0 / (ENVELOPE_SECS * sample_rate.max(1_000.0))).exp(),
            freq: Sweep::new(freq, sample_rate),
            amount: ramp,
            original: ramp,
            sub: ramp,
            output: ramp,
            channels: [0, 1].map(|_| Channel::new(sample_rate, freq)),
            sub_low: butter4(sample_rate, FilterKind::LowPass, freq * SUB_CUTOFF),
            flip: 1.0,
            last: 0.0,
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [freq, amount, original, sub, output] = self.values;
        self.amount.set_target(amount);
        self.original.set_target(original);
        self.sub.set_target(sub);
        self.output.set_target(10.0f32.powf(output / 20.0));
        self.freq.set(freq);
        if !self.primed {
            self.snap();
        }
    }

    fn tune(&mut self, freq: f32) {
        for ch in &mut self.channels {
            tune(&mut ch.band, freq);
            tune(&mut ch.clean, freq);
            tune_now(&mut ch.cut, freq, BUTTER2_Q);
        }
        tune(&mut self.sub_low, freq * SUB_CUTOFF);
    }

    fn filters(&mut self) -> impl Iterator<Item = &mut Biquad> {
        self.channels
            .iter_mut()
            .flat_map(Channel::filters)
            .chain(self.sub_low.iter_mut())
    }

    fn snap(&mut self) {
        for r in [
            &mut self.amount,
            &mut self.original,
            &mut self.sub,
            &mut self.output,
        ] {
            r.snap();
        }
        let freq = self.freq.snap();
        self.tune(freq);
    }
}

impl Effect for BassEnhancer {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.filters().for_each(Biquad::reset);
        for ch in &mut self.channels {
            ch.envelope = 0.0;
        }
        self.flip = 1.0;
        self.last = 0.0;
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if sr.is_finite() && sr >= 1_000.0 {
            let values = self.values;
            *self = Self::new(sr);
            self.values = values;
            self.apply();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if let Some(freq) = self.freq.tick() {
                self.tune(freq);
            }
            let amount = self.amount.tick();
            let original = self.original.tick();
            let sub = self.sub.tick();
            let output = self.output.tick();
            let mut band = 0.0;
            for (ch, io) in self.channels.iter_mut().zip([&mut *l, &mut *r]) {
                let x = sanitize(*io).clamp(-INPUT_LIMIT, INPUT_LIMIT);
                let low = run(&mut ch.band, x);
                band += 0.5 * low;
                let made = ch.harmonics(low, self.release);
                let cut = ch.cut.process_sample(x);
                *io = x + (cut - x) * (1.0 - original) + made * amount;
            }
            if self.last <= 0.0 && band > 0.0 {
                self.flip = -self.flip;
            }
            self.last = band;
            let deep = run(&mut self.sub_low, band * self.flip) * sub;
            *l = sanitize((*l + deep) * output);
            *r = sanitize((*r + deep) * output);
        }
    }
}

impl RackEffect for BassEnhancer {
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

    fn build(values: [f32; PARAMS.len()]) -> BassEnhancer {
        let mut fx = BassEnhancer::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Ausgang im eingeschwungenen Zustand, 1 s lang, damit jede ganze Frequenz aufgeht.
    fn settled(values: [f32; PARAMS.len()], input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        build(values).process(&mut l, &mut r);
        l.split_off(l.len() - 48_000)
    }

    /// Pegel von `freq` in dB, 0 dB ist ein Sinus mit Amplitude 1.
    fn level(x: &[f32], freq: f32) -> f32 {
        to_db((4.0 * power_at(x, freq)).sqrt())
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(BassEnhancer::new(sr)));
    }

    #[test]
    fn neutral_settings_change_nothing() {
        let input = noise(9_600, 1);
        let (mut l, mut r) = (input.clone(), input.clone());
        build([90.0, 0.0, 1.0, 0.0, 0.0]).process(&mut l, &mut r);
        assert!(l.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn a_low_note_gains_its_second_to_fifth_harmonic() {
        let out = settled([90.0, 1.0, 1.0, 0.0, 0.0], &sine(50.0, 72_000));
        for (n, floor) in [(2.0, -8.0), (3.0, -8.0), (4.0, -12.0), (5.0, -15.0)] {
            assert!(
                level(&out, 50.0 * n) > floor,
                "{n}: {}",
                level(&out, 50.0 * n)
            );
        }
        // Weitere Vielfache bleiben klein, Toene dazwischen gibt es nicht.
        assert!(level(&out, 300.0) < -20.0, "{}", level(&out, 300.0));
        for freq in [75.0, 125.0, 275.0, 990.0] {
            assert!(level(&out, freq) < -60.0, "{freq}: {}", level(&out, freq));
        }
    }

    #[test]
    fn the_amount_of_harmonics_follows_the_input_level() {
        let quiet: Vec<f32> = sine(50.0, 72_000).iter().map(|v| v * 0.01).collect();
        let values = [90.0, 1.0, 1.0, 0.0, 0.0];
        let loud = level(&settled(values, &sine(50.0, 72_000)), 100.0);
        assert!((loud - level(&settled(values, &quiet), 100.0) - 40.0).abs() < 0.2);
    }

    #[test]
    fn the_original_bass_can_be_removed_while_its_harmonics_stay() {
        let out = settled([120.0, 1.0, 0.0, 0.0, 0.0], &sine(50.0, 72_000));
        assert!(level(&out, 50.0) < -13.0, "{}", level(&out, 50.0));
        assert!(level(&out, 150.0) > -8.0, "{}", level(&out, 150.0));
        let high = settled([120.0, 0.0, 0.0, 0.0, 0.0], &sine(2_000.0, 72_000));
        assert!(level(&high, 2_000.0).abs() < 0.1);
    }

    #[test]
    fn the_sub_is_one_octave_below_the_note() {
        let out = settled([90.0, 0.0, 1.0, 1.0, 0.0], &sine(80.0, 72_000));
        assert!(level(&out, 40.0) > -8.0, "{}", level(&out, 40.0));
        assert!(level(&out, 120.0) < level(&out, 40.0) - 15.0);
    }

    #[test]
    fn highs_stay_untouched() {
        let out = settled([90.0, 1.0, 1.0, 1.0, 0.0], &sine(3_000.0, 72_000));
        assert!((rms(&out) / rms(&sine(3_000.0, 48_000)) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn defaults_keep_the_level() {
        let input: Vec<f32> = [(55.0, 0.4), (220.0, 0.2), (1_760.0, 0.1)]
            .into_iter()
            .fold(vec![0.0; 72_000], |acc, (f, g)| {
                acc.iter()
                    .zip(sine(f, 72_000))
                    .map(|(a, s)| a + g * s)
                    .collect()
            });
        let out = settled(PARAMS.map(|p| p.default), &input);
        assert!(to_db(rms(&out) / rms(&input)).abs() < 3.0);
    }

    #[test]
    fn changes_glide() {
        let input: Vec<f32> = sine(60.0, 19_200).iter().map(|v| v * 0.5).collect();
        let values = [90.0, 0.0, 1.0, 0.0, 0.0];
        let out = run_with_change(&mut build(values), &input, 9_700, |fx| {
            fx.set_param(1, 1.0);
            fx.set_param(2, 0.0);
            fx.set_param(3, 1.0);
        });
        assert!(max_step(&out) < 0.05, "{}", max_step(&out));
    }

    #[test]
    fn moving_the_frequency_does_not_click() {
        let input: Vec<f32> = sine(50.0, 36_000).iter().map(|v| v * 0.3).collect();
        for (from, to) in [(40.0, 250.0), (250.0, 40.0)] {
            let fixed = |freq| {
                let values = [freq, 0.4, 1.0, 0.0, 0.0];
                max_step(&run_with_change(&mut build(values), &input, 0, |_| {})[12_000..])
            };
            let mut fx = build([from, 0.4, 1.0, 0.0, 0.0]);
            let out = run_with_change(&mut fx, &input, 24_000, |fx| fx.set_param(0, to));
            let (step, steady) = (max_step(&out[24_000..]), fixed(from).max(fixed(to)));
            assert!(
                step < 1.5 * steady,
                "{from} auf {to}: {step} statt {steady}"
            );
        }
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        crate::rack::imager::turn_every_knob(|| Box::new(BassEnhancer::new(SR)));
    }
}
