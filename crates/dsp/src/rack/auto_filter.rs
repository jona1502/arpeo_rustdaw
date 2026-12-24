//! Filter mit LFO und Huellkurve.
//!
//! Verfahren: Ein Zustandsfilter je Kanal ([`crate::svf::Svf`]) als Tiefpass, Hochpass oder
//! Bandpass. Die Grenzfrequenz wandert in Oktaven: ein Sinus LFO bewegt sie um bis zu drei
//! Oktaven auf und ab, die Huellkurve des Eingangs um bis zu fuenf Oktaven nach oben oder, bei
//! negativem Anteil, nach unten. Beide Kanaele teilen sich LFO und Huellkurve, das Stereobild
//! bleibt stehen.
//!
//! Hohe Resonanz hebt die Grenzfrequenz stark an. Zum Ausgleich sinkt der Pegel mit steigender
//! Resonanz, der Bandpass bleibt in der Bandmitte bei 0 dB. Der Ausgleich liegt vor dem Filter:
//! was darin schon schwingt, wird beim Zudrehen der Resonanz nicht nachtraeglich lauter. Ein
//! Wechsel der Art blendet in 10 ms vom alten Filter auf ein neues, das leer beginnt.

use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::lfo::Lfo;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, Smoothed, coef, ramp_len};
use crate::svf::{FilterMode, Svf};

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 9] = [
    Param::choice("Art", &["Tiefpass", "Hochpass", "Bandpass"], 0),
    Param::log("Frequenz", (30.0, 18_000.0), 2_500.0, Unit::Hz),
    Param::percent("Resonanz", 0.35),
    Param::log("LFO Rate", (0.05, 20.0), 0.5, Unit::Hz),
    Param::percent("LFO Tiefe", 0.3),
    Param::linear("Hüllkurve", (-1.0, 1.0), 0.3, Unit::Percent),
    Param::log("Attack", (0.1, 100.0), 5.0, Unit::Ms),
    Param::log("Release", (5.0, 1_000.0), 150.0, Unit::Ms),
    Param::percent("Mix", 1.0),
];

const GLIDE_SECS: f32 = 0.02;
const FADE_SECS: f32 = 0.01;
/// Oktaven bei vollem LFO und voller Huellkurve.
const LFO_OCTAVES: f32 = 3.0;
const ENVELOPE_OCTAVES: f32 = 5.0;
/// Zeitkonstante des Ausgleichs der Resonanz in Sekunden.
const LEVEL_SECS: f32 = 0.005;
/// Hoechste Resonanz des Filters, bleibt unter der Selbstschwingung.
const MAX_RESONANCE: f32 = 0.85;
/// Alle so viele Samples wandert die Grenzfrequenz.
const UPDATE_EVERY: u32 = 4;
const INPUT_LIMIT: f32 = 1_000.0;

/// Filter beider Kanaele mit fester Art.
#[derive(Clone)]
struct Pair {
    mode: FilterMode,
    filters: [Svf; 2],
    /// Ausgleich der Resonanz vor dem Filter. Sein Ziel knickt bei Daempfung 1, das wuerde ein
    /// steiles Filter anregen, deshalb folgt er traege.
    level: Smoothed,
    /// Der Ausgleich beginnt mit dem naechsten Sample direkt auf seinem Ziel.
    fresh: bool,
}

impl Pair {
    fn new(sr: f32, mode: FilterMode) -> Self {
        let mut pair = Self {
            mode,
            filters: [0, 1].map(|_| Svf::new(sr)),
            level: Smoothed::new(1.0),
            fresh: true,
        };
        pair.set_mode(mode);
        pair
    }

    fn set_mode(&mut self, mode: FilterMode) {
        self.mode = mode;
        self.filters.iter_mut().for_each(|f| f.set_mode(mode));
    }

    fn tune(&mut self, hz: f32, resonance: f32) {
        self.filters
            .iter_mut()
            .for_each(|f| f.set_params(hz, resonance));
    }

    /// Filtert ein Sample je Kanal und gleicht die Resonanz aus.
    fn tick(&mut self, input: [f32; 2], damping: f32, coef: f32) -> [f32; 2] {
        let goal = match self.mode {
            FilterMode::BandPass => damping,
            FilterMode::LowPass | FilterMode::HighPass => damping.min(1.0).sqrt().sqrt(),
        };
        // Beim Bandpass knickt nichts, und seine Spitze stimmt nur mit dem genauen Wert.
        let jump = self.fresh || self.mode == FilterMode::BandPass;
        self.level.set(goal, 0.0, f32::MAX, jump);
        self.fresh = false;
        let level = self.level.next(coef);
        let [l, r] = &mut self.filters;
        [l.process(input[0] * level), r.process(input[1] * level)]
    }

    fn reset(&mut self) {
        self.filters.iter_mut().for_each(Svf::reset);
        self.fresh = true;
    }
}

fn mode_of(value: f32) -> FilterMode {
    match value as u32 {
        0 => FilterMode::LowPass,
        1 => FilterMode::HighPass,
        _ => FilterMode::BandPass,
    }
}

/// Bewegtes Filter.
pub struct AutoFilter {
    values: [f32; PARAMS.len()],
    sample_rate: f32,
    primed: bool,
    lfo: Lfo,
    /// Grundfrequenz als Zweierlogarithmus.
    pitch: Ramp,
    /// Zweierlogarithmus von 1 minus Resonanz. So waechst die Guete auf dem ganzen Weg gleichmaessig
    /// statt erst am Ende.
    resonance: Ramp,
    rate: Ramp,
    depth: Ramp,
    amount: Ramp,
    mix: Ramp,
    attack: f32,
    release: f32,
    envelope: f32,
    until_update: u32,
    damping: f32,
    level_coef: f32,
    now: Pair,
    old: Pair,
    /// Anteil des neuen Filters beim Wechsel der Art.
    fade: Ramp,
}

impl AutoFilter {
    /// Baut den Effekt mit den Vorgaben der Tabelle.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let values = PARAMS.map(|p| p.default);
        let ramp = Ramp::new(0.0, ramp_len(GLIDE_SECS, sample_rate));
        let pair = Pair::new(sample_rate, mode_of(values[0]));
        let mut fx = Self {
            values,
            sample_rate,
            primed: false,
            lfo: Lfo::new(sample_rate),
            pitch: ramp,
            resonance: ramp,
            rate: ramp,
            depth: ramp,
            amount: ramp,
            mix: ramp,
            attack: 1.0,
            release: 1.0,
            envelope: 0.0,
            until_update: 0,
            damping: 1.0,
            level_coef: coef(LEVEL_SECS, sample_rate),
            now: pair.clone(),
            old: pair,
            fade: Ramp::new(1.0, ramp_len(FADE_SECS, sample_rate)),
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [
            _,
            freq,
            resonance,
            rate,
            depth,
            amount,
            attack,
            release,
            mix,
        ] = self.values;
        self.pitch.set_target(freq.log2());
        self.resonance
            .set_target((1.0 - resonance * MAX_RESONANCE).log2());
        self.rate.set_target(rate);
        self.depth.set_target(depth * LFO_OCTAVES);
        self.amount.set_target(amount * ENVELOPE_OCTAVES);
        self.mix.set_target(mix);
        self.attack = coef(attack * 0.001, self.sample_rate);
        self.release = coef(release * 0.001, self.sample_rate);
        if !self.primed {
            self.snap();
        }
    }

    fn snap(&mut self) {
        for r in [
            &mut self.pitch,
            &mut self.resonance,
            &mut self.rate,
            &mut self.depth,
            &mut self.amount,
            &mut self.mix,
        ] {
            r.snap();
        }
        self.now.set_mode(mode_of(self.values[0]));
        self.fade.set_target(1.0);
        self.fade.snap();
    }

    /// Beginnt eine Ueberblendung, sobald die letzte fertig ist.
    fn switch_mode(&mut self) {
        let mode = mode_of(self.values[0]);
        if self.fade.is_settled() && mode != self.now.mode {
            // Der Ausgleich ist je Art verschieden, alte Zustaende passen deshalb nicht.
            std::mem::swap(&mut self.old, &mut self.now);
            self.now.reset();
            self.now.set_mode(mode);
            self.until_update = 0;
            self.fade.set_target(0.0);
            self.fade.snap();
            self.fade.set_target(1.0);
        }
    }

    fn tune(&mut self, wave: f32) {
        let octaves = wave * self.depth.get() + self.envelope.min(1.0) * self.amount.get();
        let hz = (self.pitch.get() + octaves)
            .exp2()
            .clamp(20.0, self.sample_rate * 0.45);
        let resonance = 1.0 - self.resonance.get().exp2();
        // Daempfung wie im Filter, dort nicht abfragbar.
        self.damping = 2.0 * (1.0 - resonance) * (1.0 - resonance);
        self.now.tune(hz, resonance);
        self.old.tune(hz, resonance);
    }
}

impl Effect for AutoFilter {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.lfo.set_phase(0.0);
        self.envelope = 0.0;
        self.until_update = 0;
        self.now.reset();
        self.old.reset();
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
            self.switch_mode();
            let input = [*l, *r].map(|x| sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT));
            let peak = input[0].abs().max(input[1].abs());
            let k = if peak > self.envelope {
                self.attack
            } else {
                self.release
            };
            self.envelope = flush_denormal(self.envelope + (peak - self.envelope) * k);
            let moving = !self.resonance.is_settled();
            for ramp in [
                &mut self.pitch,
                &mut self.resonance,
                &mut self.depth,
                &mut self.amount,
            ] {
                ramp.tick();
            }
            self.lfo.set_rate_hz(self.rate.tick());
            let wave = self.lfo.next_sample();
            // Bewegt sich die Resonanz, dann ohne Stufen: der Ausgleich steht vor dem Filter.
            if self.until_update == 0 || moving {
                self.until_update = UPDATE_EVERY;
                self.tune(wave);
            }
            self.until_update -= 1;

            let mut wet = self.now.tick(input, self.damping, self.level_coef);
            if !self.fade.is_settled() {
                let new = self.fade.tick();
                let old = self.old.tick(input, self.damping, self.level_coef);
                for (w, o) in wet.iter_mut().zip(old) {
                    *w = o + (*w - o) * new;
                }
            }
            let mix = self.mix.tick();
            *l = sanitize(input[0] * (1.0 - mix) + wet[0] * mix);
            *r = sanitize(input[1] * (1.0 - mix) + wet[1] * mix);
        }
    }
}

impl RackEffect for AutoFilter {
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
    use crate::testutil::{
        SR, gain_db_at, max_step, noise, rms, run_with_change, sine, to_db, turn_click,
    };

    fn build(values: [f32; PARAMS.len()]) -> AutoFilter {
        let mut fx = AutoFilter::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Stehendes Filter ohne LFO und Huellkurve.
    fn still(kind: f32, freq: f32, resonance: f32) -> [f32; PARAMS.len()] {
        [kind, freq, resonance, 1.0, 0.0, 0.0, 5.0, 100.0, 1.0]
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(AutoFilter::new(sr)));
    }

    #[test]
    fn mix_zero_is_the_dry_signal() {
        let input = noise(4_800, 1);
        let mut values = PARAMS.map(|p| p.default);
        values[8] = 0.0;
        let (mut l, mut r) = (input.clone(), input.clone());
        build(values).process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn each_kind_keeps_its_own_range() {
        // Bei Resonanz 0,35 ist der Verlust im Durchlassbereich unter 1 dB.
        let gain = |kind, freq| gain_db_at(&mut build(still(kind, 1_000.0, 0.35)), freq);
        assert!(gain(0.0, 100.0).abs() < 1.0 && gain(0.0, 10_000.0) < -30.0);
        assert!(gain(1.0, 10_000.0).abs() < 1.0 && gain(1.0, 100.0) < -30.0);
        assert!(gain(2.0, 1_000.0).abs() < 0.3);
        assert!(gain(2.0, 100.0) < -15.0 && gain(2.0, 10_000.0) < -15.0);
    }

    #[test]
    fn resonance_lifts_the_cutoff_against_the_passband() {
        let peak = |res| {
            gain_db_at(&mut build(still(0.0, 1_000.0, res)), 1_000.0)
                - gain_db_at(&mut build(still(0.0, 1_000.0, res)), 100.0)
        };
        assert!(peak(0.0) < -3.0);
        assert!(peak(1.0) > 20.0, "{}", peak(1.0));
        assert!(gain_db_at(&mut build(still(2.0, 1_000.0, 1.0)), 1_000.0).abs() < 1.0);
    }

    #[test]
    fn the_lfo_opens_and_closes_the_filter_at_its_rate() {
        let mut values = still(0.0, 1_000.0, 0.0);
        (values[3], values[4]) = (4.0, 1.0);
        let (mut l, mut r) = (sine(2_000.0, 48_000), sine(2_000.0, 48_000));
        build(values).process(&mut l, &mut r);
        let levels: Vec<f32> = l.chunks(480).map(rms).collect();
        let hi = levels.iter().copied().fold(0.0, f32::max);
        let lo = levels.iter().copied().fold(1.0, f32::min);
        assert!(to_db(hi / lo) > 25.0, "{}", to_db(hi / lo));
        let mid = (hi * lo).sqrt();
        let rises = levels
            .windows(2)
            .filter(|w| w[0] < mid && w[1] >= mid)
            .count();
        assert_eq!(rises, 4);
    }

    #[test]
    fn the_envelope_opens_or_closes_with_the_level() {
        let gain = |amount: f32, level: f32| {
            let mut values = still(0.0, 500.0, 0.0);
            values[5] = amount;
            let input: Vec<f32> = sine(1_000.0, 24_000).iter().map(|v| v * level).collect();
            let (mut l, mut r) = (input.clone(), input.clone());
            build(values).process(&mut l, &mut r);
            to_db(rms(&l[12_000..]) / rms(&input[12_000..]))
        };
        assert!(gain(1.0, 0.8) > gain(1.0, 0.01) + 6.0);
        assert!(gain(-1.0, 0.8) < gain(-1.0, 0.01) - 20.0);
    }

    #[test]
    fn defaults_keep_the_level_of_music() {
        let input: Vec<f32> = [(60.0, 0.3), (220.0, 0.25), (880.0, 0.15), (3_520.0, 0.08)]
            .into_iter()
            .fold(vec![0.0; 48_000], |acc, (f, g)| {
                acc.iter()
                    .zip(sine(f, 48_000))
                    .map(|(a, s)| a + g * s)
                    .collect()
            });
        let (mut l, mut r) = (input.clone(), input.clone());
        AutoFilter::new(SR).process(&mut l, &mut r);
        let change = to_db(rms(&l) / rms(&input));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn changes_of_kind_and_frequency_do_not_click() {
        let input = sine(200.0, 9_600);
        let out = run_with_change(&mut build(still(0.0, 2_000.0, 0.0)), &input, 4_860, |fx| {
            fx.set_param(0, 1.0);
            fx.set_param(0, 2.0);
            fx.set_param(1, 200.0);
            fx.set_param(2, 0.5);
        });
        assert!(max_step(&out) < 0.04, "{}", max_step(&out));
    }

    #[test]
    fn turning_knobs_at_high_resonance_does_not_burst() {
        let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        for freq in [60.0, 1_000.0] {
            for kind in [0.0, 1.0, 2.0] {
                for (knob, from, to) in [
                    (2, 1.0, 0.0),
                    (2, 0.0, 1.0),
                    (0, kind, (kind + 1.0) % 3.0),
                    (0, kind, (kind + 2.0) % 3.0),
                    (1, freq, freq * 4.0),
                    (1, freq * 4.0, freq),
                ] {
                    let mut fx = build(still(kind, freq, 1.0));
                    fx.set_param(knob, from);
                    let input: Vec<f32> = sine(freq, 48_000).iter().map(|v| v * 0.3).collect();
                    let out = run_with_change(&mut fx, &input, 24_000, |fx| fx.set_param(knob, to));
                    // Lauter als vorher, nachher oder der Eingang darf es dazwischen nicht werden.
                    let steady = peak(&out[14_400..24_000])
                        .max(peak(&out[38_400..]))
                        .max(0.3);
                    let during = peak(&out[24_000..38_400]);
                    assert!(
                        during < 1.15 * steady,
                        "{freq} Hz, Art {kind}, Regler {knob} {from} auf {to}: {during} statt {steady}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        crate::rack::checks::turn_every_knob(|| Box::new(AutoFilter::new(SR)));
    }

    #[test]
    fn jumping_the_resonance_does_not_click() {
        for hz in [41.3, 223.7] {
            for kind in 0..3 {
                let make = || {
                    let mut fx = AutoFilter::new(SR);
                    fx.set_param(0, kind as f32);
                    fx.set_param(1, 2_500.0);
                    fx.set_param(8, 1.0);
                    fx
                };
                let click = turn_click(make, |fx, t| fx.set_param(2, t), hz);
                assert!(click < 1.0, "Art {kind}, {hz} Hz: {click}");
            }
        }
    }
}
