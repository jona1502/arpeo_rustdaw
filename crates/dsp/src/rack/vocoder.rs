//! Vocoder: der Eingang formt einen eingebauten Klang.
//!
//! Die Stimme laeuft durch 16 bis 24 Bandpaesse (je zwei Stufen, 100 Hz bis 9 kHz), ihre Pegel
//! steuern dieselben Baender des Traegers. Der Traeger ist ein Akkord aus bandbegrenzten Saegen
//! (PolyBLEP), je Ton zwei leicht verstimmte, die mit der Breite nach links und rechts ruecken.
//! Ein fester Ausgleich je Band hebt den Abfall der Saege auf, der Klang bekommt so die Hoehen der
//! Stimme und nicht die des Traegers. Zischlaute haben keine Tonhoehe und gehen deshalb als
//! Hochpass direkt durch, solange die Hoehen der Stimme ueberwiegen.
//!
//! Ohne Latenz. Es gibt keine Puffer, `process` allokiert, sperrt und paniert nicht.

use super::tuner::{NOTES, to_hz};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::osc::{Oscillator, Waveform};
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Smoothed, coef};
use std::f32::consts::PI;

/// Regler des Effekts.
pub const PARAMS: [Param; 10] = [
    Param::choice("Grundton", NOTES, 0),
    Param::choice("Akkord", &["Einklang", "Major", "Minor", "Quinte"], 1),
    Param::choice("Oktave", &["1", "2", "3", "4"], 1),
    Param::choice("Bänder", &["16", "20", "24"], 1),
    Param::log("Attack", (0.5, 100.0), 4.0, Unit::Ms),
    Param::log("Release", (5.0, 500.0), 40.0, Unit::Ms),
    Param::percent("Zischlaute", 0.6),
    Param::percent("Breite", 0.6),
    Param::linear("Pegel", (-24.0, 12.0), 0.0, Unit::Db),
    Param::percent("Mix", 1.0),
];

const MAX_BANDS: usize = 24;
const LOW_HZ: f32 = 100.0;
const HIGH_HZ: f32 = 9_000.0;
/// Hochpass der Zischlaute.
const HISS_HZ: f32 = 5_000.0;
const TONES: usize = 3;
/// Halbtoene ueber dem Grundton je Akkord.
const CHORDS: [&[f32]; 4] = [&[0.0], &[0.0, 4.0, 7.0], &[0.0, 3.0, 7.0], &[0.0, 7.0]];
/// Verstimmung der beiden Saegen eines Tons in Cent.
const DETUNE_CENTS: f32 = 6.0;
/// Samples zwischen zwei Berechnungen der Frequenzen.
const RETUNE: u8 = 16;
/// Kehrwert der stummen Zeit nach einem Wechsel der Baender (20 ms).
const HOLD_RATE: f32 = 50.0;
const MIN_SR: f32 = 8_000.0;
const MAX_INPUT: f32 = 1.0e4;

type Bands = [f32; MAX_BANDS];

/// Zwei Bandpass Stufen (TPT) fuer alle Baender auf einmal.
#[derive(Clone, Copy)]
struct Bank {
    state: [[Bands; 2]; 2],
}

/// Gemeinsame Koeffizienten aller Baenke.
#[derive(Clone, Copy)]
struct Tuning {
    a1: Bands,
    a2: Bands,
    a3: Bands,
    k: Bands,
}

impl Bank {
    const EMPTY: Self = Self {
        state: [[[0.0; MAX_BANDS]; 2]; 2],
    };

    fn run(&mut self, input: &Bands, t: &Tuning) -> Bands {
        let mut x = *input;
        for [s1, s2] in &mut self.state {
            for b in 0..MAX_BANDS {
                let v3 = x[b] - s2[b];
                let v1 = t.a1[b] * s1[b] + t.a2[b] * v3;
                let v2 = s2[b] + t.a2[b] * s1[b] + t.a3[b] * v3;
                s1[b] = flush_denormal(2.0 * v1 - s1[b]);
                s2[b] = flush_denormal(2.0 * v2 - s2[b]);
                x[b] = v1 * t.k[b];
            }
        }
        x
    }
}

/// Vocoder mit eingebautem Traeger.
pub struct Vocoder {
    sr: f32,
    values: [f32; PARAMS.len()],
    primed: bool,
    tuning: Tuning,
    /// Ausgleich fuer den Abfall der Saege je Band und sein Ziel.
    tilt: Bands,
    tilt_goal: Bands,
    bands: usize,
    /// Blendet beim Wechsel der Baender kurz aus und wieder ein.
    duck: f32,
    /// Rest der stummen Zeit nach dem Wechsel, von 1 bis 0.
    hold: f32,
    voice: Bank,
    carrier: [Bank; 2],
    envelope: Bands,
    attack: f32,
    release: f32,
    smooth: f32,
    glide: f32,
    /// Zaehlt bis zur naechsten Berechnung der Frequenzen.
    tick: u8,
    saws: [[Oscillator; 2]; TONES],
    pitch: [Smoothed; TONES],
    level: [Smoothed; TONES],
    hiss: [[Biquad; 2]; 2],
    loud: [f32; 2],
    open: f32,
    hiss_amount: Smoothed,
    width: Smoothed,
    gain: Smoothed,
    mix: Smoothed,
}

impl Vocoder {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, 768_000.0)
        } else {
            48_000.0
        };
        let saw = || {
            let mut o = Oscillator::new(sr);
            o.set_waveform(Waveform::Saw);
            o
        };
        let high = |q| Biquad::new(sr, FilterKind::HighPass, HISS_HZ, q, 0.0);
        let mut fx = Self {
            sr,
            values: PARAMS.map(|p| p.default),
            primed: false,
            tuning: Tuning {
                a1: [0.0; MAX_BANDS],
                a2: [0.0; MAX_BANDS],
                a3: [0.0; MAX_BANDS],
                k: [0.0; MAX_BANDS],
            },
            tilt: [0.0; MAX_BANDS],
            tilt_goal: [0.0; MAX_BANDS],
            bands: 0,
            duck: 1.0,
            hold: 0.0,
            voice: Bank::EMPTY,
            carrier: [Bank::EMPTY; 2],
            envelope: [0.0; MAX_BANDS],
            attack: 1.0,
            release: 1.0,
            smooth: 1.0,
            glide: 1.0,
            tick: 0,
            saws: std::array::from_fn(|_| [saw(), saw()]),
            pitch: [Smoothed::new(0.0); TONES],
            level: [Smoothed::new(0.0); TONES],
            // Butterworth vierter Ordnung.
            hiss: std::array::from_fn(|_| [high(0.541), high(1.307)]),
            loud: [0.0; 2],
            open: 0.0,
            hiss_amount: Smoothed::new(PARAMS[6].default),
            width: Smoothed::new(PARAMS[7].default),
            gain: Smoothed::new(1.0),
            mix: Smoothed::new(PARAMS[9].default),
        };
        fx.set_sample_rate(sr);
        fx
    }

    fn wanted_bands(&self) -> usize {
        16 + 4 * self.values[3] as usize
    }

    /// Verteilt die Baender gleichmaessig ueber die Oktaven. Loescht die Filter.
    fn design(&mut self) {
        self.bands = self.wanted_bands().min(MAX_BANDS);
        let ratio = self.ratio();
        // Zwei Stufen sind schmaler als eine, die Guete ist deshalb kleiner als die Teilung.
        let quality = 0.8 / (ratio.sqrt() - 1.0 / ratio.sqrt());
        let t = &mut self.tuning;
        for b in 0..MAX_BANDS {
            let hz = LOW_HZ * ratio.powi(b as i32);
            let g = (PI * (hz / self.sr).min(0.45)).tan();
            t.k[b] = 1.0 / quality;
            t.a1[b] = 1.0 / (1.0 + g * (g + t.k[b]));
            t.a2[b] = g * t.a1[b];
            t.a3[b] = g * t.a2[b];
        }
        self.voice = Bank::EMPTY;
        self.carrier = [Bank::EMPTY; 2];
        self.envelope = [0.0; MAX_BANDS];
        self.tune();
        self.tilt = self.tilt_goal;
    }

    /// Verhaeltnis benachbarter Bandmitten, das unterste Band liegt bei [`LOW_HZ`].
    fn ratio(&self) -> f32 {
        let high = HIGH_HZ.min(0.4 * self.sr);
        (high / LOW_HZ).powf(1.0 / (self.bands - 1) as f32)
    }

    /// Setzt Toene und Pegel des Akkords.
    fn tune(&mut self) {
        let chord = CHORDS[(self.values[1] as usize).min(CHORDS.len() - 1)];
        let root = 24.0 + 12.0 * self.values[2] + self.values[0];
        for i in 0..TONES {
            if let Some(tone) = chord.get(i) {
                self.pitch[i].set(root + tone, 0.0, 127.0, !self.primed);
            }
            let wanted = if i < chord.len() { 1.0 } else { 0.0 };
            self.level[i].set(wanted, 0.0, 1.0, !self.primed);
        }
        // Oberton f einer Saege mit Grundton g hat den Pegel g / f. In breiten Baendern addieren
        // sich mehrere, in schmalen liegt hoechstens einer.
        let base = to_hz(root);
        let ratio = self.ratio();
        let share = ratio.sqrt() - 1.0 / ratio.sqrt();
        for (b, goal) in self.tilt_goal.iter_mut().enumerate() {
            let hz = LOW_HZ * ratio.powi(b as i32);
            let lines = (chord.len() as f32 * share * hz / base).max(1.0);
            *goal = if b < self.bands {
                hz / base / lines.sqrt()
            } else {
                0.0
            };
        }
        if !self.primed {
            self.tilt = self.tilt_goal;
        }
    }

    /// Traeger links und rechts.
    fn carrier(&mut self, width: f32) -> [f32; 2] {
        let mut pair = [0.0f32; 2];
        self.tick = (self.tick + 1) % RETUNE;
        for i in 0..TONES {
            let level = self.level[i].next(self.smooth);
            let semis = self.pitch[i].next(self.glide);
            if level < 1e-4 {
                continue;
            }
            if self.tick == 0 {
                let [low, high] = &mut self.saws[i];
                low.set_frequency(to_hz(semis - DETUNE_CENTS / 100.0));
                high.set_frequency(to_hz(semis + DETUNE_CENTS / 100.0));
            }
            for (side, saw) in self.saws[i].iter_mut().enumerate() {
                pair[side] += saw.next_sample() * level;
            }
        }
        let (middle, half) = (0.5 * (pair[0] + pair[1]), 0.5 * (pair[0] - pair[1]) * width);
        [middle + half, middle - half]
    }

    /// Anteil der Zischlaute je Kanal, offen nur wenn die Hoehen ueberwiegen.
    fn hiss(&mut self, x: [f32; 2], amount: f32) -> [f32; 2] {
        let mut high = x;
        for (v, stages) in high.iter_mut().zip(&mut self.hiss) {
            for f in stages {
                *v = f.process_sample(*v);
            }
        }
        let power = |v: [f32; 2]| v[0] * v[0] + v[1] * v[1];
        for (loud, now) in self.loud.iter_mut().zip([power(x), power(high)]) {
            *loud = flush_denormal(*loud + (now - *loud) * self.glide);
        }
        // Voll offen ab der Haelfte der Leistung ueber 5 kHz.
        let share = self.loud[1] / (self.loud[0] + 1e-9);
        let wanted = ((share - 0.15) / 0.35).clamp(0.0, 1.0);
        self.open = flush_denormal(self.open + (wanted - self.open) * self.glide);
        high.map(|v| v * self.open * amount)
    }

    fn smoothers(&mut self) -> impl Iterator<Item = &mut Smoothed> {
        [
            &mut self.hiss_amount,
            &mut self.width,
            &mut self.gain,
            &mut self.mix,
        ]
        .into_iter()
        .chain(&mut self.pitch)
        .chain(&mut self.level)
    }
}

impl Effect for Vocoder {
    fn reset(&mut self) {
        self.primed = false;
        self.design();
        self.smoothers().for_each(Smoothed::snap);
        for (i, saw) in self.saws.iter_mut().flatten().enumerate() {
            saw.reset_phase(0.37 * i as f32);
        }
        for f in self.hiss.iter_mut().flatten() {
            f.reset();
        }
        self.loud = [0.0; 2];
        self.open = 0.0;
        self.tick = RETUNE - 1;
        (self.duck, self.hold) = (1.0, 0.0);
    }

    /// Loescht den Zustand und allokiert nicht.
    fn set_sample_rate(&mut self, sr: f32) {
        if !sr.is_finite() {
            return;
        }
        self.sr = sr.clamp(MIN_SR, 768_000.0);
        self.smooth = coef(0.02, self.sr);
        self.glide = coef(0.005, self.sr);
        self.attack = coef(self.values[4] / 1_000.0, self.sr);
        self.release = coef(self.values[5] / 1_000.0, self.sr);
        for saw in self.saws.iter_mut().flatten() {
            saw.set_sample_rate(self.sr);
        }
        for f in self.hiss.iter_mut().flatten() {
            f.set_sample_rate(self.sr);
        }
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let fade = 200.0 / self.sr;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r].map(|v| sanitize(v).clamp(-MAX_INPUT, MAX_INPUT));
            if self.bands != self.wanted_bands() {
                self.duck -= fade;
                if self.duck <= 0.0 {
                    self.design();
                    self.hold = 1.0;
                }
            } else if self.hold > 0.0 {
                // Die leeren Filter klingen erst ein, das bleibt stumm.
                self.hold -= HOLD_RATE / self.sr;
            } else if self.duck < 1.0 {
                self.duck = (self.duck.max(0.0) + fade).min(1.0);
            }
            let parts = self
                .voice
                .run(&[0.5 * (x[0] + x[1]); MAX_BANDS], &self.tuning);
            for (e, p) in self.envelope.iter_mut().zip(parts) {
                let p = p.abs();
                let k = if self.hold > 0.0 {
                    self.glide
                } else if p > *e {
                    self.attack
                } else {
                    self.release
                };
                *e = flush_denormal(*e + (p - *e) * k);
            }
            let k = self.smooth;
            for (t, goal) in self.tilt.iter_mut().zip(&self.tilt_goal) {
                *t += (goal - *t) * k;
            }
            let width = self.width.next(k);
            let carrier = self.carrier(width);
            let amount = self.hiss_amount.next(k);
            let hiss = self.hiss(x, amount);
            let gain = self.gain.next(k) * self.duck.max(0.0);
            let mix = self.mix.next(k);
            for (side, out) in [l, r].into_iter().enumerate() {
                let shaped: Bands =
                    std::array::from_fn(|b| carrier[side] * self.envelope[b] * self.tilt[b]);
                let sum: f32 = self.carrier[side].run(&shaped, &self.tuning).iter().sum();
                let wet = sum * gain * MAKEUP + hiss[side];
                *out = sanitize(x[side] + (wet - x[side]) * mix);
            }
        }
    }
}

/// Bringt den Klang auf den Pegel der Stimme.
const MAKEUP: f32 = 3.3;

impl RackEffect for Vocoder {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(param) = PARAMS.get(index) else {
            return;
        };
        let Some(value) = param.accept(value) else {
            return;
        };
        self.values[index] = value;
        let jump = !self.primed;
        match index {
            0..=2 => self.tune(),
            3 if jump => self.design(),
            4 => self.attack = coef(value / 1_000.0, self.sr),
            5 => self.release = coef(value / 1_000.0, self.sr),
            6 => self.hiss_amount.set(value, 0.0, 1.0, jump),
            7 => self.width.set(value, 0.0, 1.0, jump),
            8 => self.gain.set(10.0f32.powf(value / 20.0), 0.0, 4.0, jump),
            9 => self.mix.set(value, 0.0, 1.0, jump),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::rack::tuner::probe::{self, *};
    use crate::testutil::{SR, noise};
    use std::f64::consts::TAU;

    #[test]
    fn passes_the_shared_checks() {
        checks::check(|sr| Box::new(Vocoder::new(sr)));
    }

    #[test]
    fn vocoder_sings_the_chord_with_the_formants_of_the_voice() {
        let x = voice(SR, 1.2, |_| 131.7);
        let mut fx = Vocoder::new(SR);
        // Einklang A, mono, viele Baender.
        for (i, v) in [(0, 9.0), (1, 0.0), (2, 1.0), (3, 2.0), (7, 0.0)] {
            fx.set_param(i, v);
        }
        let (l, r) = run(&mut fx, &x);
        assert_eq!(l, r);
        let tail = &l[24_000..];
        // Die zwei Saegen liegen 6 Cent um den Ton, gemessen wird ihre Mitte.
        let off = cents_off(tail, SR, 110.0);
        println!("Vocoder: {off:.2} Cent");
        assert!(off.abs() < 8.0, "{off}");
        let gain = db(rms(tail) / rms(&x[24_000..]));
        println!("Vocoder Pegel gegen die Stimme: {gain:.1} dB");
        assert!(gain.abs() < 4.0, "{gain}");
        let old = level_at(tail, SR, 131.7) / level_at(tail, SR, 110.0);
        assert!(
            db(old) < -30.0,
            "Tonhoehe der Stimme bleibt hoerbar: {}",
            db(old)
        );
        // Umgekehrt zum Abfall der Saege ragt der Formant bei 700 Hz ueber beide Nachbarn.
        // Kurze Fenster, darin sind die beiden verstimmten Saegen noch eine Linie.
        let level = |k: f64| {
            let power = |w: &[f32]| level_at(w, SR, 110.0 * k).powi(2);
            0.5 * db(tail.chunks(2_400).map(power).sum())
        };
        println!(
            "Vocoder 330/660/1650 Hz: {:.0} {:.0} {:.0} dB",
            level(3.0),
            level(6.0),
            level(15.0)
        );
        assert!(level(6.0) > level(3.0) + 3.0 && level(6.0) > level(15.0) + 6.0);
    }

    #[test]
    fn vocoder_keeps_the_level_for_every_chord() {
        let mut range = (f64::MAX, f64::MIN);
        let x = voice(SR, 0.25, |_| 150.0);
        // Jeder Akkord in jeder Oktave, dazu die uebrigen Zahlen der Baender.
        let chords = (0..16).map(|i| [i / 4, i % 4, 1]);
        for [chord, octave, bands] in chords.chain([[1, 1, 0], [1, 1, 2]]) {
            let mut fx = Vocoder::new(SR);
            for (i, v) in [(1, chord), (2, octave), (3, bands)] {
                fx.set_param(i, v as f32);
            }
            let (l, _) = run(&mut fx, &x);
            let gain = db(rms(&l[4_800..]) / rms(&x[4_800..]));
            range = (range.0.min(gain), range.1.max(gain));
        }
        println!("Vocoder Pegel ueber alle Akkorde: {range:.1?} dB");
        assert!(range.0 > -5.0 && range.1 < 5.0, "{range:?}");
    }

    #[test]
    fn vocoder_is_silent_without_a_voice_and_passes_hiss() {
        let mut fx = Vocoder::new(SR);
        let (l, _) = run(&mut fx, &vec![0.0; 9_600]);
        assert!(l.iter().all(|v| v.abs() < 1e-6));
        // Zischen oberhalb von 5 kHz als dichte Folge von Toenen.
        let hiss: Vec<f32> = (0..24_000)
            .map(|i| {
                (0..40)
                    .map(|k| {
                        let f = 5_600.0 + 170.0 * f64::from(k);
                        (TAU * f * i as f64 / f64::from(SR) + f64::from(k * k)).sin()
                    })
                    .sum::<f64>() as f32
                    * 0.02
            })
            .collect();
        let top = |amount: f32| {
            let mut fx = Vocoder::new(SR);
            fx.set_param(6, amount);
            level_at(&run(&mut fx, &hiss).0[12_000..], SR, 9_510.0)
        };
        let (without, with) = (top(0.0), top(1.0));
        assert!(db(with / without) > 12.0, "{without} {with}");
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(Vocoder::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn without_mix_the_input_comes_back_bit_exact_after_the_latency() {
        let mut fx = Vocoder::new(SR);
        fx.set_param(9, 0.0);
        let x = noise(12_000, 3);
        let d = fx.latency_samples();
        assert_eq!(run(&mut fx, &x).0[d..], x[..x.len() - d]);
    }

    #[test]
    fn moving_a_knob_does_not_click() {
        check_knobs(|| Box::new(Vocoder::new(SR)));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| {
            let mut fx = Vocoder::new(sr);
            fx.set_param(3, 2.0);
            Box::new(fx)
        });
    }
}
