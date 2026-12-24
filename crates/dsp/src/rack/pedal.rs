//! Verzerrer nach Art von Bodenpedalen.
//!
//! Signalweg je Kanal: Hochpass vor der Kennlinie, Verstaerkung, eine begrenzende Kennlinie,
//! sanfter Tiefpass, Klangregelung (Tiefen und Hoehen Kuhschwanz) und Ausgang. Die vier Arten
//! unterscheiden sich nur in ihren Werten:
//!
//! * Overdrive: weich, der Bass bleibt vor der Kennlinie weg und laeuft sauber daneben her.
//! * Distortion: haerter und mit mehr Verstaerkung, leicht unsymmetrisch.
//! * Fuzz: fast ein Rechteck mit verschobenem Arbeitspunkt, daher auch gerade Obertoene.
//! * Boost: fast sauber, erst mit viel Drive etwas Waerme.
//!
//! Die Kennlinie mischt ein kubisches Polynom mit harter Begrenzung. Gegen Spiegelungen laeuft sie
//! mit vierfacher Rate und gibt statt des Funktionswerts den Mittelwert ueber die Strecke zwischen
//! zwei Samples aus (Differenz der Stammfunktion durch die Schrittweite). Das nimmt gerade die
//! Obertoene heraus, die sich sonst um Vielfache der vierfachen Rate ins Hoerbare spiegeln.
//!
//! Der Ausgang wird so nachgefuehrt, dass ein Sinus mit Spitze -12 dB bei jedem Drive den gleichen
//! Effektivwert behaelt. Leiseres wird mit viel Drive lauter, das ist die Kompression der
//! Verzerrung. Latenz 39 Samples bei jeder Abtastrate, der Mix verzoegert das Trockensignal
//! gleich.

use super::amp::{Halfband, REFERENCE, clean_input};
use super::preamp73::dc_coef;
use super::util::{Knobs, Steps, aim, db_gain, smoothstep, valid_rate};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, ramp_len};
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

const KIND: usize = 0;
const DRIVE: usize = 1;
const TONE: usize = 2;
const LOWS: usize = 3;
const MIX: usize = 4;
const OUTPUT: usize = 5;

/// Regler von [`Pedal`], die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 6] = [
    Param::choice("Art", &["Overdrive", "Distortion", "Fuzz", "Boost"], 0),
    Param::percent("Drive", 0.4),
    // In der Mitte neutral, links dunkler, rechts heller.
    Param::percent("Ton", 0.5),
    Param::linear("Tiefen", (-12.0, 12.0), 0.0, Unit::Db),
    Param::percent("Mix", 1.0),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

/// Klangregelung: Eckfrequenzen in Hz und groesste Aenderung des Tons in dB.
const TONE_HZ: f32 = 1_600.0;
const TONE_DB: f32 = 14.0;
const LOWS_HZ: f32 = 140.0;
/// Dauer des Umschaltens der Art in Sekunden.
const FADE_SECS: f32 = 0.04;
/// Bei dieser Frequenz wird der Pegel nachgefuehrt.
const MATCH_HZ: f32 = 600.0;
/// Kleinere Schritte rechnet die Kennlinie in der Mitte aus statt ueber die Differenz.
const MIN_STEP: f64 = 1e-5;

/// Eine Art. Alle Werte gleiten beim Umschalten.
#[derive(Clone, Copy)]
struct Voice {
    /// Hochpass vor der Kennlinie in Hz.
    low_hz: f32,
    /// Verstaerkung bei Drive 0 und 1 in dB.
    gain_db: (f32, f32),
    /// Anteil der harten Begrenzung.
    hard: f32,
    /// Arbeitspunkt, macht die Kennlinie unsymmetrisch.
    bias: f32,
    /// Anteil des unverzerrten Eingangs.
    clean: f32,
    /// Tiefpass nach der Kennlinie in Hz.
    top_hz: f32,
}

const VOICES: [Voice; 4] = [
    Voice {
        low_hz: 400.0,
        gain_db: (4.0, 38.0),
        hard: 0.0,
        bias: 0.04,
        clean: 0.5,
        top_hz: 7_000.0,
    },
    Voice {
        low_hz: 120.0,
        gain_db: (8.0, 48.0),
        hard: 0.5,
        bias: 0.1,
        clean: 0.0,
        top_hz: 6_500.0,
    },
    Voice {
        low_hz: 50.0,
        gain_db: (16.0, 60.0),
        hard: 1.0,
        bias: 0.35,
        clean: 0.0,
        top_hz: 5_000.0,
    },
    Voice {
        low_hz: 20.0,
        gain_db: (-10.0, 12.0),
        hard: 0.0,
        bias: 0.1,
        clean: 0.0,
        top_hz: 22_000.0,
    },
];

impl Voice {
    /// Die Art zum Wert der Wahl.
    fn of(kind: f32) -> Self {
        VOICES[(kind.max(0.0) as usize).min(VOICES.len() - 1)]
    }

    /// Zwischenwert auf geradem Weg zu `to`, nicht ueber andere Arten.
    fn toward(&self, to: &Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a * (1.0 - t) + b * t;
        Self {
            low_hz: mix(self.low_hz, to.low_hz),
            gain_db: (
                mix(self.gain_db.0, to.gain_db.0),
                mix(self.gain_db.1, to.gain_db.1),
            ),
            hard: mix(self.hard, to.hard),
            bias: mix(self.bias, to.bias),
            clean: mix(self.clean, to.clean),
            top_hz: mix(self.top_hz, to.top_hz),
        }
    }
}

/// Kennlinie: 0 ist ein kubisches Polynom, 1 harte Begrenzung, beide enden bei 1.
fn curve(x: f64, hard: f64) -> f64 {
    let x = x.clamp(-1.0, 1.0);
    let soft = x * (1.5 - 0.5 * x * x);
    soft + hard * (x - soft)
}

/// Stammfunktion von [`curve`].
fn curve_area(x: f64, hard: f64) -> f64 {
    let a = x.abs();
    let (soft, clip) = if a >= 1.0 {
        (a - 0.375, a - 0.5)
    } else {
        let x2 = x * x;
        (x2 * (0.75 - 0.125 * x2), 0.5 * x2)
    };
    soft + hard * (clip - soft)
}

/// Mittelwert der Kennlinie zwischen zwei Eingangswerten.
fn curve_mean(from: f64, to: f64, hard: f64) -> f64 {
    let step = to - from;
    if step.abs() < MIN_STEP {
        curve(0.5 * (from + to), hard)
    } else {
        (curve_area(to, hard) - curve_area(from, hard)) / step
    }
}

/// Werte der Kennlinie fuer ein Sample.
#[derive(Clone, Copy)]
struct Drive {
    gain: f32,
    hard: f32,
    bias: f32,
    clean: f32,
    level: f32,
    low_k: f32,
    top_k: f32,
}

/// Zustand eines Kanals.
struct Channel {
    outer: Halfband,
    inner: Halfband,
    /// Macht die Latenz des inneren Filters zu einer ganzen Zahl Samples.
    pad: f32,
    low: f32,
    top: f32,
    last: f64,
    dc: f32,
    /// Trockensignal, so lang wie die Latenz.
    dry: Vec<f32>,
    pos: usize,
    tone: Biquad,
    lows: Biquad,
}

impl Channel {
    fn new(sr: f32) -> Self {
        let (outer, inner) = (Halfband::new(32), Halfband::new(16));
        let latency = outer.latency() + inner.latency().div_ceil(2);
        let shelf = |kind, hz| Biquad::new(sr, kind, hz, FRAC_1_SQRT_2, 0.0);
        Self {
            outer,
            inner,
            pad: 0.0,
            low: 0.0,
            top: 0.0,
            last: 0.0,
            dc: 0.0,
            dry: prefaulted_line(latency),
            pos: 0,
            tone: shelf(FilterKind::HighShelf, TONE_HZ),
            lows: shelf(FilterKind::LowShelf, LOWS_HZ),
        }
    }

    fn reset(&mut self) {
        self.outer.reset();
        self.inner.reset();
        (self.pad, self.low, self.top, self.dc) = (0.0, 0.0, 0.0, 0.0);
        self.last = 0.0;
        self.dry.fill(0.0);
        self.pos = 0;
        self.tone.reset();
        self.lows.reset();
    }

    /// Ein Sample der vierfachen Rate.
    fn shape(&mut self, x: f32, d: &Drive) -> f32 {
        self.low += d.low_k * (x - self.low);
        let hard = f64::from(d.hard);
        let input = f64::from((x - self.low) * d.gain);
        let bias = f64::from(d.bias);
        let y = curve_mean(self.last + bias, input + bias, hard) - curve(bias, hard);
        self.last = input;
        self.top += d.top_k * (y as f32 + d.clean * x - self.top);
        self.top
    }

    /// Verzerrtes und trockenes Signal, gleich verzoegert.
    fn tick(&mut self, x: f32, d: &Drive, dc_k: f32) -> (f32, f32) {
        let wide = self.outer.up(x).map(|x| {
            let [a, b] = self.inner.up(x);
            let pair = [self.shape(a, d), self.shape(b, d)];
            std::mem::replace(&mut self.pad, self.inner.down(pair))
        });
        // Erst der Pegel, dann die Gleichanteil Sperre: sonst hebt ein Wechsel der Art ihren Rest an.
        let y = self.outer.down(wide) * d.level;
        self.dc += dc_k * (y - self.dc);
        for state in [&mut self.low, &mut self.top, &mut self.dc] {
            *state = flush_denormal(*state);
        }
        let y = self.tone.process_sample(y - self.dc);
        let wet = self.lows.process_sample(y);
        let dry = self
            .dry
            .get_mut(self.pos)
            .map_or(x, |slot| std::mem::replace(slot, x));
        self.pos = if self.pos + 1 < self.dry.len() {
            self.pos + 1
        } else {
            0
        };
        (wet, dry)
    }
}

/// Verzerrer mit vier Arten, siehe Moduldoku.
pub struct Pedal {
    sr: f32,
    steps: Steps,
    knobs: Knobs<6>,
    /// Gewaehlte Art, die Art beim letzten Umschalten und der Weg dazwischen.
    kind: f32,
    from: Voice,
    fade: Ramp,
    gain: Ramp,
    hard: Ramp,
    bias: Ramp,
    clean: Ramp,
    level: Ramp,
    low_k: Ramp,
    top_k: Ramp,
    mix: Ramp,
    output: Ramp,
    dc_k: f32,
    channels: [Channel; 2],
}

/// Pegelausgleich: Effektivwert des Bezugstons vor und nach der Kennlinie.
fn match_level(gain: f32, voice: &Voice) -> f32 {
    const POINTS: usize = 32;
    let (hard, bias) = (f64::from(voice.hard), f64::from(voice.bias));
    // Betrag des Hochpasses und des Tiefpasses beim Bezugston.
    let ratio = voice.low_hz / MATCH_HZ;
    let peak = REFERENCE / (1.0 + ratio * ratio).sqrt();
    let (mut sum, mut square) = (0.0, 0.0);
    for i in 0..POINTS {
        let s = (TAU * (i as f32 + 0.5) / POINTS as f32).sin();
        let y = curve(f64::from(s * peak * gain) + bias, hard) as f32 + voice.clean * s * REFERENCE;
        sum += y;
        square += y * y;
    }
    let mean = sum / POINTS as f32;
    let power = (square / POINTS as f32 - mean * mean).max(1e-9);
    REFERENCE * FRAC_1_SQRT_2 / power.sqrt()
}

impl Pedal {
    /// Baut den Effekt, hier wird allokiert.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        let ramp = steps.ramp(0.0);
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            kind: PARAMS[KIND].default,
            from: Voice::of(PARAMS[KIND].default),
            fade: Ramp::new(1.0, ramp_len(FADE_SECS, steps.rate(sr))),
            gain: ramp,
            hard: ramp,
            bias: ramp,
            clean: ramp,
            level: ramp,
            low_k: ramp,
            top_k: ramp,
            mix: ramp,
            output: ramp,
            dc_k: dc_coef(sr),
            channels: [Channel::new(sr), Channel::new(sr)],
        }
    }

    fn voice(&self) -> Voice {
        let to = Voice::of(self.kind);
        self.from.toward(&to, smoothstep(self.fade.get()))
    }

    /// Schaltet die Art um, auch mitten im Umschalten ohne Sprung.
    fn set_kind(&mut self, value: f32) {
        let Some(kind) = PARAMS[KIND].accept(value).filter(|k| *k != self.kind) else {
            return;
        };
        self.from = self.voice();
        self.kind = kind;
        self.fade = Ramp::new(0.0, ramp_len(FADE_SECS, self.steps.rate(self.sr)));
        self.fade.set_target(1.0);
    }

    /// Ein Rechenschritt: aus den Reglern werden Ziele, solange sie sich bewegen.
    fn step(&mut self) {
        let (moved, jump) = self.knobs.advance();
        if jump {
            self.fade.snap();
        }
        if !moved && self.fade.is_settled() {
            return;
        }
        self.fade.tick();
        let voice = self.voice();
        let (lo, hi) = voice.gain_db;
        let gain = db_gain(lo + (hi - lo) * self.knobs.get(DRIVE));
        let one_pole = |hz: f32| 1.0 - (-TAU * hz / (4.0 * self.sr)).exp();
        for (ramp, value) in [
            (&mut self.gain, gain),
            (&mut self.hard, voice.hard),
            (&mut self.bias, voice.bias),
            (&mut self.clean, voice.clean),
            (&mut self.level, match_level(gain, &voice)),
            (&mut self.low_k, one_pole(voice.low_hz)),
            (&mut self.top_k, one_pole(voice.top_hz)),
            (&mut self.mix, self.knobs.get(MIX)),
            (&mut self.output, db_gain(self.knobs.get(OUTPUT))),
        ] {
            aim(ramp, value, jump);
        }
        let tone = TONE_DB * (2.0 * self.knobs.get(TONE) - 1.0);
        let lows = self.knobs.get(LOWS);
        for ch in &mut self.channels {
            ch.tone.set_params(TONE_HZ, FRAC_1_SQRT_2, tone);
            ch.lows.set_params(LOWS_HZ, FRAC_1_SQRT_2, lows);
            if jump {
                ch.tone.snap();
                ch.lows.snap();
            }
        }
    }
}

impl Effect for Pedal {
    fn reset(&mut self) {
        self.channels.iter_mut().for_each(Channel::reset);
        self.steps = Steps::new(self.sr);
        let mut knobs = Knobs::new(&PARAMS, self.steps.rate(self.sr));
        knobs.restart(&self.knobs);
        self.knobs = knobs;
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if let Some(sr) = valid_rate(sr) {
            let mut next = Self::new(sr);
            next.knobs.restart(&self.knobs);
            next.set_kind(self.kind);
            *self = next;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            if self.steps.tick() {
                self.step();
            }
            let drive = Drive {
                gain: self.gain.tick(),
                hard: self.hard.tick(),
                bias: self.bias.tick(),
                clean: self.clean.tick(),
                level: self.level.tick(),
                low_k: self.low_k.tick(),
                top_k: self.top_k.tick(),
            };
            let (mix, output) = (self.mix.tick(), self.output.tick());
            for (io, ch) in [l, r].into_iter().zip(&mut self.channels) {
                let (wet, dry) = ch.tick(clean_input(*io), &drive, self.dc_k);
                // Als Summe zweier Anteile, damit Mix 0 genau das Trockensignal ist.
                *io = sanitize((dry * (1.0 - mix) + wet * mix) * output);
            }
        }
    }
}

impl RackEffect for Pedal {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
        if index == KIND {
            self.set_kind(value);
        }
    }

    fn latency_samples(&self) -> usize {
        self.channels[0].dry.len()
    }
}

#[cfg(test)]
mod tests {
    use super::super::amp::tests::{
        default_level_change, harmonic_db, measured_latency, render, scaled, tone_db,
    };
    use super::super::tuner::probe;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, run_with_change, sine, to_db};

    fn pedal(settings: &[(usize, f32)]) -> Pedal {
        let mut fx = Pedal::new(SR);
        for (i, v) in settings {
            fx.set_param(*i, *v);
        }
        fx
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Pedal::new(sr)));
    }

    #[test]
    fn no_knob_clicks() {
        // Fuzz verstaerkt am meisten, die Vorgabe prueft `check_knobs`.
        checks::turn_every_knob(|| Box::new(pedal(&[(KIND, 2.0)])));
        probe::check_knobs(|| Box::new(Pedal::new(SR)));
    }

    #[test]
    fn reset_equals_a_new_instance() {
        probe::check_reset(|| pedal(&[(KIND, 2.0), (DRIVE, 0.8), (MIX, 0.5)]));
    }

    #[test]
    fn block_length_does_not_change_the_sound() {
        let x = scaled(&noise(12_000, 4), 0.3);
        let whole = render(&mut pedal(&[(KIND, 1.0)]), &x);
        let mut fx = pedal(&[(KIND, 1.0)]);
        let mut parts = x.clone();
        let mut rest = &mut parts[..];
        for len in [0, 1, 7, 2_048].into_iter().cycle() {
            let (now, later) = rest.split_at_mut(len.min(rest.len()));
            fx.process(now, &mut now.to_vec());
            rest = later;
            if rest.is_empty() {
                break;
            }
        }
        assert_eq!(whole, parts);
    }

    #[test]
    fn dry_mix_is_the_input_after_the_latency() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = Pedal::new(sr);
            fx.set_param(MIX, 0.0);
            let x = noise(4_000, 2);
            let d = fx.latency_samples();
            assert_eq!(d, 39);
            assert_eq!(render(&mut fx, &x)[d..], x[..x.len() - d]);
        }
        // Der sauberste Klang liegt auf derselben Verzoegerung.
        let measured = measured_latency(&mut pedal(&[(KIND, 3.0), (DRIVE, 0.0)]));
        assert_eq!(measured, 39);
    }

    #[test]
    fn kinds_differ_in_their_harmonics() {
        let harmonic = |kind, drive, n| {
            harmonic_db(&mut pedal(&[(KIND, kind), (DRIVE, drive)]), 500.0, 0.25, n)
        };
        let thirds = [3.0, 0.0, 1.0, 2.0].map(|kind| harmonic(kind, 0.0, 3));
        assert!(thirds[0] < -35.0, "{thirds:?}");
        assert!(thirds.windows(2).all(|w| w[0] < w[1] - 1.5), "{thirds:?}");
        for kind in 0..4 {
            let kind = kind as f32;
            let (some, much) = (harmonic(kind, 0.0, 3), harmonic(kind, 1.0, 3));
            assert!(much > some + 1.0, "{kind}: {some} {much}");
        }
        // Der verschobene Arbeitspunkt gibt dem Fuzz auch gerade Obertoene.
        let even = harmonic(2.0, 0.0, 2);
        assert!((-40.0..-10.0).contains(&even), "{even}");
    }

    #[test]
    fn overdrive_keeps_the_bass_cleaner_than_the_mids() {
        let third = |f| harmonic_db(&mut pedal(&[(DRIVE, 0.2)]), f, 0.25, 3);
        assert!(third(80.0) < third(1_000.0) - 6.0);
    }

    #[test]
    fn aliases_stay_low_even_in_full_fuzz() {
        for kind in 0..4 {
            for freq in [2_900.0, 5_100.0, 7_300.0] {
                let mut fx = pedal(&[(KIND, kind as f32), (DRIVE, 1.0)]);
                let out = render(&mut fx, &scaled(&sine(freq, 14_400), 0.25));
                // Alle 100 Hz bis 16 kHz, was kein Oberton ist, ist eine Spiegelung.
                let worst = (1..160)
                    .map(|k| k as f32 * 100.0)
                    .filter(|f| f % freq != 0.0)
                    .map(|f| tone_db(&out, f, freq))
                    .fold(f32::MIN, f32::max);
                println!("{kind} {freq}: {worst:.1} dB");
                assert!(worst < -55.0, "{kind} {freq}: {worst}");
            }
        }
    }

    #[test]
    fn loudness_stays_put_over_drive() {
        for kind in 0..4 {
            for drive in [0.0, 0.5, 1.0] {
                for (freq, limit) in [(300.0, 3.5), (600.0, 1.0), (1_200.0, 2.0)] {
                    let mut fx = pedal(&[(KIND, kind as f32), (DRIVE, drive)]);
                    let out = render(&mut fx, &scaled(&sine(freq, 4_800), 0.25));
                    let db = to_db(rms(&out[2_400..]) / 0.1768);
                    assert!(db.abs() < limit, "{kind} {drive} {freq}: {db}");
                }
            }
            let change = default_level_change(&mut pedal(&[(KIND, kind as f32)]));
            println!("{kind}: {change:.1} dB");
            assert!(change.abs() < 3.0, "{kind}: {change}");
        }
    }

    #[test]
    fn switching_kinds_does_not_overshoot() {
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let x = scaled(&sine(220.0, 14_400), 0.3);
        for drive in [0.0, 1.0] {
            for (from, to) in (0..16).map(|i| (i / 4, i % 4)).filter(|(a, b)| a != b) {
                let mut fx = pedal(&[(KIND, from as f32), (DRIVE, drive)]);
                let change = |fx: &mut Pedal| fx.set_param(KIND, to as f32);
                let out = run_with_change(&mut fx, &x, 7_207, change);
                let calm = peak(&out[4_800..7_200]).max(peak(&out[12_000..]));
                let worst = to_db(peak(&out[7_207..]) / calm);
                assert!(worst < 2.0, "{from} auf {to}, Drive {drive}: {worst:.1} dB");
            }
        }
    }

    #[test]
    fn tone_and_lows_move_their_range() {
        let at = |settings: &[(usize, f32)], freq| {
            let mut fx = pedal(&[(KIND, 3.0), (DRIVE, 0.0)]);
            settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
            let out = render(&mut fx, &scaled(&sine(freq, 9_600), 0.03));
            to_db(rms(&out[4_800..]))
        };
        let change = |i, v, f| at(&[(i, v)], f) - at(&[], f);
        assert!(change(TONE, 1.0, 8_000.0) > 12.0);
        assert!(change(TONE, 0.0, 8_000.0) < -12.0);
        assert!(change(TONE, 1.0, 100.0).abs() < 0.5);
        assert!(change(LOWS, 12.0, 50.0) > 10.0);
        assert!(change(LOWS, -12.0, 50.0) < -10.0);
        assert!(change(LOWS, 12.0, 3_000.0).abs() < 0.5);
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Pedal::new(sr)));
    }
}
