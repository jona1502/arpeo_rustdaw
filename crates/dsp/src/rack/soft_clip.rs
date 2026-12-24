//! Weicher Clipper fuer Summe, Bus und Spur.
//!
//! Unter der Schwelle bleibt jedes Sample, wie es ist. Darueber biegt die Kennlinie mit
//! stetiger Steigung ab und naehert sich 0 dBFS, ohne sie je zu ueberschreiten: Mit `o` ueber
//! der Schwelle und `r` als Platz bis 0 dBFS bleibt `r * o / (r + o)` uebrig. Weggenommen wird
//! also `o * o / (r + o)`. Jeder Kanal rechnet fuer sich.
//!
//! Der Regler Eingang hebt davor an und faehrt das Signal in die Decke, so wird es lauter. Bei
//! 0 dB aendert er kein Bit.
//!
//! Gegen Spiegelungen laeuft die Kennlinie mit vierfacher Rate. Gefiltert wird dabei nur, was sie
//! wegnimmt, und das wird vom verzoegerten Eingang abgezogen. Solange nichts ueber der Schwelle
//! liegt, ist der Ausgang deshalb bitgleich mit dem Eingang, die Filter faerben nichts.
//!
//! Das Filter kann nach harten Kanten ueberschwingen. Eine Klemme haelt danach jedes Sample unter
//! 0 dBFS, erst dann kommt der Regler Ausgang. Latenz 19 Samples bei jeder Abtastrate.

use super::amp::{Halfband, clean_input};
use super::util::{Knobs, Steps, aim, db_gain, level_db, valid_rate};
use super::{Param, RackEffect, Unit};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::Ramp;

const INPUT: usize = 0;
const THRESHOLD: usize = 1;
const OUTPUT: usize = 2;

/// Regler von [`SoftClip`], die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 3] = [
    Param::linear("Eingang", (0.0, 18.0), 0.0, Unit::Db),
    Param::linear("Schwelle", (-24.0, 0.0), -4.0, Unit::Db),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

/// Was die Kennlinie von `x` wegnimmt, mit dem Vorzeichen von `x`. `threshold` ist hoechstens 1.
fn excess(x: f32, threshold: f32) -> f32 {
    let over = x.abs() - threshold;
    if over > 0.0 {
        (over * over / (1.0 - threshold + over)).copysign(x)
    } else {
        0.0
    }
}

/// Zustand eines Kanals.
struct Channel {
    outer: Halfband,
    inner: Halfband,
    /// Macht die Latenz des inneren Filters zu einer ganzen Zahl Samples.
    pad: f32,
    /// Eingang, so lang wie die Latenz.
    line: Vec<f32>,
    pos: usize,
}

impl Channel {
    fn new() -> Self {
        let (outer, inner) = (Halfband::new(16), Halfband::new(8));
        let latency = outer.latency() + inner.latency().div_ceil(2);
        Self {
            outer,
            inner,
            pad: 0.0,
            line: prefaulted_line(latency),
            pos: 0,
        }
    }

    fn reset(&mut self) {
        self.outer.reset();
        self.inner.reset();
        self.pad = 0.0;
        self.line.fill(0.0);
        self.pos = 0;
    }

    fn tick(&mut self, x: f32, threshold: f32) -> f32 {
        let wide = self.outer.up(x).map(|x| {
            let pair = self.inner.up(x).map(|x| excess(x, threshold));
            std::mem::replace(&mut self.pad, self.inner.down(pair))
        });
        let taken = self.outer.down(wide);
        let input = self
            .line
            .get_mut(self.pos)
            .map_or(x, |slot| std::mem::replace(slot, x));
        self.pos = if self.pos + 1 < self.line.len() {
            self.pos + 1
        } else {
            0
        };
        (input - taken).clamp(-1.0, 1.0)
    }
}

/// Weicher Clipper, siehe Moduldoku.
pub struct SoftClip {
    sr: f32,
    steps: Steps,
    knobs: Knobs<3>,
    input: Ramp,
    threshold: Ramp,
    output: Ramp,
    channels: [Channel; 2],
    /// Groesster Wert vor der Kennlinie im letzten Stueck, fuer die Anzeige.
    peak: f32,
}

impl SoftClip {
    /// Baut den Effekt, hier wird allokiert.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            input: steps.ramp(1.0),
            threshold: steps.ramp(1.0),
            output: steps.ramp(1.0),
            channels: [Channel::new(), Channel::new()],
            peak: 0.0,
        }
    }

    /// Ein Rechenschritt: aus den Reglern werden Ziele, solange sie sich bewegen.
    fn step(&mut self) {
        let (moved, jump) = self.knobs.advance();
        if moved {
            let threshold = db_gain(self.knobs.get(THRESHOLD)).min(1.0);
            aim(&mut self.input, db_gain(self.knobs.get(INPUT)), jump);
            aim(&mut self.threshold, threshold, jump);
            aim(&mut self.output, db_gain(self.knobs.get(OUTPUT)), jump);
        }
    }
}

impl Effect for SoftClip {
    fn reset(&mut self) {
        self.channels.iter_mut().for_each(Channel::reset);
        self.peak = 0.0;
        self.steps = Steps::new(self.sr);
        let mut knobs = Knobs::new(&PARAMS, self.steps.rate(self.sr));
        knobs.restart(&self.knobs);
        self.knobs = knobs;
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if let Some(sr) = valid_rate(sr) {
            let mut next = Self::new(sr);
            next.knobs.restart(&self.knobs);
            *self = next;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.peak = 0.0;
        for (l, r) in left.iter_mut().zip(right) {
            if self.steps.tick() {
                self.step();
            }
            let input = self.input.tick();
            let (threshold, output) = (self.threshold.tick().min(1.0), self.output.tick());
            for (io, ch) in [l, r].into_iter().zip(&mut self.channels) {
                let x = clean_input(*io) * input;
                self.peak = self.peak.max(x.abs());
                *io = sanitize(ch.tick(x, threshold) * output);
            }
        }
    }
}

impl RackEffect for SoftClip {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn latency_samples(&self) -> usize {
        self.channels[0].line.len()
    }

    fn reduction_db(&self) -> Option<f32> {
        // Die Kennlinie nimmt der lautesten Stelle am meisten weg.
        let left = self.peak - excess(self.peak, self.threshold.get().min(1.0));
        Some(if left < self.peak {
            level_db(self.peak) - level_db(left)
        } else {
            0.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::amp::tests::{harmonic_db, measured_latency, render, scaled};
    use super::super::maximizer::Maximizer;
    use super::super::tuner::probe;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, power_at, rms, run_with_change, sine, to_db};

    fn clip(threshold: f32, output: f32) -> SoftClip {
        let mut fx = SoftClip::new(SR);
        fx.set_param(THRESHOLD, threshold);
        fx.set_param(OUTPUT, output);
        fx
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Dieselbe Kennlinie ohne Ueberabtastung, zum Vergleich.
    fn plain(x: &[f32], threshold: f32) -> Vec<f32> {
        let t = db_gain(threshold);
        x.iter().map(|x| x - excess(*x, t)).collect()
    }

    /// Kuenstlicher Beat mit 120 Schlaegen je Minute: Kick, Snare, 808 und Hi-Hat, Spitze 0 dBFS.
    fn beat() -> Vec<f32> {
        const BEAT: usize = 24_000;
        let mut out = vec![0.0f32; 16 * BEAT];
        let mut add = |at: usize, len: f32, voice: &dyn Fn(usize, f32) -> f32| {
            for (i, v) in out
                .iter_mut()
                .skip(at)
                .take((len * SR) as usize)
                .enumerate()
            {
                *v += voice(i, i as f32 / SR);
            }
        };
        let tone = |phase: f32| (std::f32::consts::TAU * phase).sin();
        let hiss = noise(48_000, 5);
        for b in 0..16 {
            let at = b * BEAT;
            if b % 2 == 0 {
                add(at, 0.35, &|_, t| {
                    let sweep = 4.5 * (1.0 - (-t / 0.03).exp());
                    0.9 * tone(50.0 * t + sweep) * (-t / 0.12).exp()
                });
            } else {
                add(at, 0.2, &|i, t| {
                    0.4 * hiss[i] * (-t / 0.05).exp() + 0.3 * tone(190.0 * t) * (-t / 0.06).exp()
                });
            }
            if b % 4 == 0 {
                add(at + 960, 1.6, &|_, t| {
                    0.45 * tone(46.0 * t) * (-t / 0.9).exp() * (t / 0.005).min(1.0)
                });
            }
            for h in 0..4 {
                add(at + h * BEAT / 4, 0.06, &|i, t| {
                    0.14 * (hiss[i + 1] - hiss[i]) * (-t / 0.015).exp()
                });
            }
        }
        let top = peak(&out);
        out.iter_mut().for_each(|v| *v /= top);
        out
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(SoftClip::new(sr)));
    }

    #[test]
    fn below_the_threshold_every_bit_stays() {
        // Mit Reserve fuer Spitzen zwischen den Samples.
        let x = scaled(&noise(9_600, 3), 0.2);
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = SoftClip::new(sr);
            let d = fx.latency_samples();
            assert_eq!(d, 19);
            assert!(d as f32 <= 0.004 * sr);
            assert_eq!(render(&mut fx, &x)[d..], x[..x.len() - d]);
            assert_eq!(fx.reduction_db(), Some(0.0));
        }
        assert_eq!(measured_latency(&mut clip(-6.0, 0.0)), 19);
    }

    #[test]
    fn the_curve_is_smooth_and_never_reaches_the_ceiling() {
        for threshold in [-24.0, -6.0, -0.5] {
            let t = db_gain(threshold);
            let y = |x: f32| x - excess(x, t);
            let step = 1e-3;
            let slopes: Vec<f32> = (0..4_000)
                .map(|i| i as f32 * step)
                .map(|x| (y(x + step) - y(x)) / step)
                .collect();
            assert!(slopes.iter().all(|s| (0.0..=1.001).contains(s)));
            let bend = 2.5 * step / (1.0 - t);
            assert!(slopes.windows(2).all(|w| (w[0] - w[1]).abs() < bend));
            assert!(y(16.0) <= 1.0 && y(16.0) > 0.94);
            assert_eq!(y(-0.7), -y(0.7));
        }
        // Ohne Platz bleibt eine harte Begrenzung.
        assert_eq!([0.5f32, 3.0].map(|x| x - excess(x, 1.0)), [0.5, 1.0]);
    }

    #[test]
    fn no_sample_passes_the_ceiling() {
        let beat = beat();
        for db in [0.0, 6.0, 12.0, 24.0] {
            for (name, x) in [
                ("Sinus 50 Hz", sine(50.0, 4_800)),
                ("Sinus 997 Hz", sine(997.0, 4_800)),
                ("Sinus 10 kHz", sine(10_000.0, 4_800)),
                ("Rauschen", noise(4_800, 8)),
                ("Beat", beat[..9_600].to_vec()),
            ] {
                for threshold in [-24.0, -6.0, 0.0] {
                    let x = scaled(&x, db_gain(db));
                    let top = peak(&render(&mut clip(threshold, 0.0), &x));
                    println!(
                        "{name} {db:+} dB, Schwelle {threshold}: {:.2} dBFS",
                        to_db(top)
                    );
                    assert!(top <= 1.0, "{name} {db} {threshold}: {top}");
                }
            }
        }
        // Erst der Regler Ausgang darf darueber hinaus.
        let x = scaled(&noise(4_800, 8), 16.0);
        let loud = peak(&render(&mut clip(-6.0, 6.0), &x));
        assert!(loud > 1.9 && loud <= db_gain(6.0) * 1.000_001, "{loud}");
    }

    #[test]
    fn the_input_drives_into_the_ceiling() {
        // Wie ein um 9 dB lauteres Signal, die Decke bleibt.
        let mut fx = clip(-6.0, 0.0);
        fx.set_param(INPUT, 9.0);
        let x = scaled(&noise(4_800, 8), 0.7);
        let out = render(&mut fx, &x);
        let louder = render(&mut clip(-6.0, 0.0), &scaled(&x, db_gain(9.0)));
        let off = out.iter().zip(&louder).map(|(a, b)| (a - b).abs());
        assert!(off.fold(0.0, f32::max) < 1e-4);
        assert!(peak(&out) <= 1.0);
        // Die Anzeige nennt nur, was der Clipper wegnimmt, nicht die Anhebung.
        let mut fx = clip(-6.0, 0.0);
        fx.set_param(INPUT, 12.0);
        render(&mut fx, &scaled(&sine(1_000.0, 480), 0.1));
        assert_eq!(fx.reduction_db(), Some(0.0));
        render(&mut fx, &scaled(&sine(1_000.0, 480), db_gain(-12.0)));
        let db = fx.reduction_db().unwrap();
        assert!((db - 2.5).abs() < 0.05, "{db}");
    }

    #[test]
    fn channels_do_not_touch_each_other() {
        let quiet = scaled(&sine(300.0, 9_600), 0.2);
        let (mut l, mut r) = (scaled(&sine(80.0, 9_600), 2.0), quiet.clone());
        clip(-6.0, 0.0).process(&mut l, &mut r);
        assert_eq!(r[19..], quiet[..quiet.len() - 19]);
        assert!(peak(&l) < 1.0);
    }

    #[test]
    fn broken_input_recovers() {
        let mut x = scaled(&sine(200.0, 4_800), 0.3);
        let clean = render(&mut SoftClip::new(SR), &x);
        for (i, v) in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30]
            .into_iter()
            .enumerate()
        {
            x[1_000 + i] = v;
        }
        let out = render(&mut SoftClip::new(SR), &x);
        assert!(out.iter().all(|v| v.abs() <= 1.0));
        assert_eq!(out[1_100..], clean[1_100..]);
    }

    #[test]
    fn oversampling_keeps_aliases_low() {
        let worst = |out: &[f32], freq: f32| {
            let out = &out[2_400..];
            let level = |f| to_db((power_at(out, f) / power_at(out, freq)).sqrt());
            (1..200)
                .map(|k| k as f32 * 100.0)
                .filter(|f| f % freq != 0.0)
                .map(level)
                .fold(f32::MIN, f32::max)
        };
        // Neben den runden Frequenzen, sonst fallen Spiegelungen auf Obertoene.
        for (freq, db, limit) in [
            (5_100.0, 0.0, -75.0),
            (5_100.0, 6.0, -65.0),
            (9_700.0, 0.0, -52.0),
            (9_700.0, 6.0, -36.0),
        ] {
            let x = scaled(&sine(freq, 50_400), db_gain(db));
            let with = worst(&render(&mut clip(-6.0, 0.0), &x), freq);
            let without = worst(&plain(&x, -6.0), freq);
            println!("{freq} Hz {db:+} dB: {with:.1} dB, ohne {without:.1} dB");
            assert!(with < limit && with < without - 10.0, "{freq} {db}: {with}");
        }
    }

    #[test]
    fn harmonics_are_odd_and_grow_with_the_level() {
        let total = |threshold: f32, level: f32| {
            let sum: f32 = [3, 5, 7, 9]
                .map(|n| harmonic_db(&mut clip(threshold, 0.0), 100.0, level, n))
                .iter()
                .map(|db| db_gain(2.0 * db))
                .sum();
            100.0 * sum.sqrt()
        };
        let thd = [0.4, 0.707, 1.0, 2.0].map(|level| total(-6.0, level));
        println!(
            "Vorgabe bei 0 dBFS: {:.2}",
            total(PARAMS[THRESHOLD].default, 1.0)
        );
        println!("Klirr bei 100 Hz, Schwelle -6 dB, in Prozent: {thd:.2?}");
        assert!(
            thd[0] < 0.01 && thd.windows(2).all(|w| w[0] < w[1]),
            "{thd:?}"
        );
        assert!((1.0..12.0).contains(&thd[2]), "{thd:?}");
        assert!(harmonic_db(&mut clip(-6.0, 0.0), 100.0, 1.0, 2) < -80.0);
    }

    #[test]
    fn the_defaults_make_a_beat_denser() {
        let x = beat();
        let density = |x: &[f32]| to_db(rms(x) / peak(x));
        let gain = density(&render(&mut SoftClip::new(SR), &x)) - density(&x);
        assert!((1.0..4.0).contains(&gain), "{gain}");
    }

    #[test]
    fn the_reduction_follows_the_loudest_sample() {
        let mut fx = clip(-6.0, 0.0);
        render(&mut fx, &scaled(&sine(1_000.0, 480), 1.0));
        // 1 wird zu 0,5 + 0,25.
        let db = fx.reduction_db().unwrap();
        assert!((db - 2.5).abs() < 0.05, "{db}");
        fx.process(&mut [0.1; 64], &mut [0.1; 64]);
        assert_eq!(fx.reduction_db(), Some(0.0));
    }

    #[test]
    fn no_knob_clicks() {
        checks::turn_every_knob(|| Box::new(SoftClip::new(SR)));
        probe::check_knobs(|| Box::new(SoftClip::new(SR)));
        // Mitten im lauten Ton: kein Schritt groesser als in beiden Ruhelagen.
        let x = scaled(&sine(60.0, 28_800), 2.0);
        let steepest = |x: &[f32]| crate::testutil::max_step(x);
        for (index, values) in [
            (INPUT, [0.0, 18.0]),
            (THRESHOLD, [-24.0, 0.0]),
            (OUTPUT, [-12.0, 12.0]),
        ] {
            for (from, to) in [(values[0], values[1]), (values[1], values[0])] {
                for at in [14_400, 14_500, 14_623] {
                    let mut fx = SoftClip::new(SR);
                    fx.set_param(index, from);
                    let out = run_with_change(&mut fx, &x, at, |fx| fx.set_param(index, to));
                    let calm = steepest(&out[4_800..at]).max(steepest(&out[24_000..]));
                    let turn = steepest(&out[at - 1..24_000]);
                    println!("{index} {from} auf {to}: {turn:.4}, in Ruhe {calm:.4}");
                    assert!(
                        turn < 1.2 * calm + 0.002,
                        "{index} {from} {to}: {turn} {calm}"
                    );
                }
            }
        }
    }

    #[test]
    fn reset_equals_a_new_instance_and_blocks_do_not_matter() {
        probe::check_reset(|| clip(-12.0, 3.0));
        let x = scaled(&noise(6_000, 4), 2.0);
        let whole = render(&mut clip(-9.0, 0.0), &x);
        let mut fx = clip(-9.0, 0.0);
        let mut parts = x;
        for part in parts.chunks_mut(37) {
            fx.process(part, &mut part.to_vec());
        }
        assert_eq!(whole, parts);
    }

    #[test]
    #[ignore = "Messung: Gewinn bei gleicher Spitze gegen den Maximizer"]
    fn loudness_against_the_maximizer() {
        let dir = std::env::var("CLIP_OUT").ok();
        let save = |name: &str, x: &[f32]| {
            if let Some(dir) = &dir {
                let bytes: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
                std::fs::write(format!("{dir}/{name}.f32"), bytes).unwrap();
            }
        };
        let x = beat();
        save("roh", &x);
        let density = |x: &[f32]| to_db(rms(x) / peak(x));
        for drive in [0.0, 6.0] {
            let x = scaled(&x, db_gain(drive));
            for threshold in [-4.0, -8.0, -12.0, -18.0] {
                let out = render(&mut clip(threshold, 0.0), &x);
                let cut = drive - to_db(peak(&out));
                // Der Maximizer nimmt denselben Spitzen gleich viel weg.
                let mut maxi = Maximizer::new(SR);
                maxi.set_param(0, -cut);
                maxi.set_param(1, 0.0);
                let other = render(&mut maxi, &scaled(&x, db_gain(-drive)));
                let gain = |y: &[f32]| density(y) - density(&x);
                println!(
                    "{drive:+} dB, Schwelle {threshold}: Spitze -{cut:.2} dB, Gewinn {:.2} dB, Maxi {:.2} dB",
                    gain(&out),
                    gain(&other)
                );
                save(&format!("clip_{drive}_{threshold}"), &out);
                save(&format!("maxi_{drive}_{threshold}"), &other);
            }
        }
    }

    #[test]
    #[ignore = "Messung: Eingang und Schwelle aus CLIP_SET, etwa 2.5/-4,6.5/-6"]
    fn drive_settings() {
        let (beat, tone) = (beat(), sine(100.0, 9_600));
        for set in std::env::var("CLIP_SET").unwrap_or_default().split(',') {
            let Some((input, threshold)) = set.split_once('/') else {
                continue;
            };
            let build = || {
                let mut fx = clip(threshold.parse().unwrap(), 0.0);
                fx.set_param(INPUT, input.parse().unwrap());
                fx
            };
            let out = render(&mut build(), &beat);
            if let Ok(dir) = std::env::var("CLIP_OUT") {
                let bytes: Vec<u8> = out.iter().flat_map(|v| v.to_le_bytes()).collect();
                std::fs::write(format!("{dir}/set_{input}_{threshold}.f32"), bytes).unwrap();
            }
            let out_tone = render(&mut build(), &tone);
            let tail = &out_tone[4_800..];
            let sum: f32 = (2..40)
                .map(|n| power_at(tail, 100.0 * n as f32) / power_at(tail, 100.0))
                .sum();
            println!(
                "Eingang {input}, Schwelle {threshold}: Spitze {:.2} dBFS, RMS {:+.2} dB, Klirr {:.1} %",
                to_db(peak(&out)),
                to_db(rms(&out) / rms(&beat)),
                100.0 * sum.sqrt()
            );
        }
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(SoftClip::new(sr)));
    }
}
