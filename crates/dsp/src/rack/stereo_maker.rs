//! Aus Mono ein breites Stereosignal machen, das in Mono unveraendert bleibt.
//!
//! Verfahren: Aus der Mitte (halbe Summe) entsteht eine kuenstliche Seite. Sie kommt links dazu
//! und wird rechts abgezogen, in der Summe faellt sie also genau heraus: Mono bleibt das Original,
//! nur der Ausgangspegel wirkt darauf. Eine schon vorhandene Seite bleibt erhalten.
//!
//! Die Seite enthaelt alle Frequenzen gleich laut, nur mit anderer Phase. Je nach Phase liegt eine
//! Frequenz dann mehr links oder mehr rechts. Der Charakter waehlt, wie die Phase laeuft:
//!
//! * Weich: sieben Allpaesse, wenige breite Bereiche wechseln die Seite. Ohne Nachklang, fuer
//!   Stimmen und Einzelspuren.
//! * Kamm: eine Verzoegerung von 9 ms, viele schmale Bereiche in gleichem Abstand. Am breitesten,
//!   Anschlaege wirken leicht verdoppelt.
//! * Dicht: vier verschachtelte Allpaesse mit Verzoegerung, unregelmaessig wie ein sehr kleiner
//!   Raum. Fuer Flaechen und Gitarren.
//!
//! Bei voller Breite sind beide Seiten im Mittel unabhaengig, aus Mono wird es dann je Seite bis
//! 3 dB lauter. Unterhalb von "Mono unter" nimmt ein Hochpass vierter Ordnung die ganze Seite weg,
//! ganz links ist er aus.

use super::tape_echo::{Sweep, tune_now};
use super::tuner::track::Line;
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, ramp_len};

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 4] = [
    Param::percent("Breite", 0.6),
    Param::log("Mono unter", (20.0, 500.0), 120.0, Unit::Hz),
    Param::choice("Charakter", &["Weich", "Kamm", "Dicht"], 0),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

const GLIDE_SECS: f32 = 0.02;
/// Bis zu dieser Frequenz ist der Mono Bereich aus.
const MONO_OFF_HZ: f32 = 20.5;
/// Guete der beiden Stufen eines Butterworth Filters vierter Ordnung.
const BUTTER4_Q: [f32; 2] = [0.541_2, 1.306_6];
const INPUT_LIMIT: f32 = 1_000.0;
/// Mitten und Guete der Allpaesse fuer "Weich".
const TURNS_HZ: [f32; 7] = [160.0, 370.0, 850.0, 1_900.0, 4_200.0, 9_000.0, 16_000.0];
const TURNS_Q: f32 = 0.9;
/// Verzoegerung fuer "Kamm" in ms.
const COMB_MS: f32 = 9.0;
/// Vorlauf fuer "Dicht" in ms. Ohne ihn stuende ein Rest des Originals in der Seite, und das Bild
/// hinge ein knappes dB nach links.
const DENSE_LEAD_MS: f32 = 1.1;
/// Verzoegerungen der Allpaesse fuer "Dicht" in ms und ihre Rueckkopplung.
const DENSE_MS: [f32; 4] = [1.3, 2.9, 5.3, 8.9];
const DENSE_BACK: f32 = 0.55;
/// So lange klingen die Verzoegerungen hoechstens nach.
const GAP_MS: f32 = 60.0;

/// Allpass aus einer Verzoegerung mit Rueckkopplung.
struct Diffuser {
    line: Line,
    delay: u64,
}

impl Diffuser {
    fn next(&mut self, now: u64, x: f32) -> f32 {
        let held = self.line.get(now.wrapping_sub(self.delay));
        let inner = flush_denormal(x + held * DENSE_BACK);
        self.line.put(now, inner);
        held - inner * DENSE_BACK
    }
}

/// Mono zu Stereo.
pub struct StereoMaker {
    values: [f32; PARAMS.len()],
    primed: bool,
    now: u64,
    width: Ramp,
    mono: Ramp,
    output: Ramp,
    /// Anteil jedes Charakters, beim Wechsel wird ueberblendet.
    shares: [Ramp; 3],
    turns: [Biquad; TURNS_HZ.len()],
    comb: Line,
    comb_delay: u64,
    dense_lead: u64,
    dense: [Diffuser; DENSE_MS.len()],
    sweep: Sweep,
    cut: [Biquad; 2],
}

impl StereoMaker {
    /// Baut den Effekt, hier wird allokiert (nicht im Audio Thread).
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 768_000.0)
        } else {
            48_000.0
        };
        let values = PARAMS.map(|p| p.default);
        let ramp = Ramp::new(0.0, ramp_len(GLIDE_SECS, sr));
        let samples = |ms: f32| ((ms * 0.001 * sr).round() as usize).max(1);
        let mut fx = Self {
            values,
            primed: false,
            now: 0,
            width: ramp,
            mono: ramp,
            output: ramp,
            shares: [ramp; 3],
            turns: TURNS_HZ.map(|hz| Biquad::new(sr, FilterKind::AllPass, hz, TURNS_Q, 0.0)),
            comb: Line::new(samples(COMB_MS) + 1),
            comb_delay: samples(COMB_MS) as u64,
            dense_lead: samples(DENSE_LEAD_MS) as u64,
            dense: DENSE_MS.map(|ms| Diffuser {
                line: Line::new(samples(ms) + 1),
                delay: samples(ms) as u64,
            }),
            sweep: Sweep::new(values[1], sr),
            cut: BUTTER4_Q.map(|q| Biquad::new(sr, FilterKind::HighPass, values[1], q, 0.0)),
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [width, mono, character, output] = self.values;
        self.width.set_target(width);
        self.mono
            .set_target(if mono > MONO_OFF_HZ { 1.0 } else { 0.0 });
        self.sweep.set(mono);
        self.output.set_target(10.0f32.powf(output / 20.0));
        for (i, share) in self.shares.iter_mut().enumerate() {
            share.set_target(if i == character as usize { 1.0 } else { 0.0 });
        }
        if !self.primed {
            self.snap();
        }
    }

    fn snap(&mut self) {
        for r in [&mut self.width, &mut self.mono, &mut self.output] {
            r.snap();
        }
        self.shares.iter_mut().for_each(Ramp::snap);
        let hz = self.sweep.snap();
        self.tune(hz);
    }

    fn tune(&mut self, hz: f32) {
        for (f, q) in self.cut.iter_mut().zip(BUTTER4_Q) {
            tune_now(f, hz, q);
        }
    }

    /// Die kuenstliche Seite zur Mitte, so laut wie sie.
    fn side(&mut self, mid: f32) -> f32 {
        let soft = self.turns.iter_mut().fold(mid, |v, f| f.process_sample(v));
        self.comb.put(self.now, mid);
        let comb = self.comb.get(self.now.wrapping_sub(self.comb_delay));
        let now = self.now;
        let early = self.comb.get(now.wrapping_sub(self.dense_lead));
        let dense = self.dense.iter_mut().fold(early, |v, d| d.next(now, v));
        self.now = self.now.wrapping_add(1);
        self.shares
            .iter_mut()
            .zip([soft, comb, dense])
            .map(|(share, v)| share.tick() * v)
            .sum()
    }
}

impl Effect for StereoMaker {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.now = 0;
        self.turns.iter_mut().for_each(Biquad::reset);
        self.cut.iter_mut().for_each(Biquad::reset);
        self.comb.clear();
        self.dense.iter_mut().for_each(|d| d.line.clear());
    }

    /// Baut den Effekt neu und allokiert, also nicht im Audio Thread aufrufen.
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
            let in_l = sanitize(*l).clamp(-INPUT_LIMIT, INPUT_LIMIT);
            let in_r = sanitize(*r).clamp(-INPUT_LIMIT, INPUT_LIMIT);
            let mid = 0.5 * (in_l + in_r);
            if let Some(hz) = self.sweep.tick() {
                self.tune(hz);
            }
            let wide = 0.5 * (in_l - in_r) + self.side(mid) * self.width.tick();
            let cut = self.cut.iter_mut().fold(wide, |v, f| f.process_sample(v));
            let side = wide + (cut - wide) * self.mono.tick();
            let out = self.output.tick();
            *l = sanitize((mid + side) * out);
            *r = sanitize((mid - side) * out);
        }
    }
}

impl RackEffect for StereoMaker {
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

    fn silent_gap_ms(&self) -> f32 {
        GAP_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, power_at, rms, sine, to_db};

    fn build(sr: f32, values: [f32; PARAMS.len()]) -> StereoMaker {
        let mut fx = StereoMaker::new(sr);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    fn run(values: [f32; PARAMS.len()], input: &[f32]) -> [Vec<f32>; 2] {
        let mut x = [input.to_vec(), input.to_vec()];
        let [l, r] = &mut x;
        build(SR, values).process(l, r);
        x
    }

    /// Aehnlichkeit beider Seiten von -1 bis 1.
    fn similarity([l, r]: &[Vec<f32>; 2]) -> f32 {
        let product: f32 = l.iter().zip(r).map(|(a, b)| a * b).sum();
        product / (rms(l) * rms(r) * l.len() as f32)
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(StereoMaker::new(sr)));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        checks::turn_every_knob(|| Box::new(StereoMaker::new(SR)));
        // Auch in den anderen Charakteren.
        for character in [1.0, 2.0] {
            checks::turn_every_knob(|| Box::new(build(SR, [0.6, 120.0, character, 0.0])));
        }
    }

    #[test]
    fn the_mono_sum_is_the_original() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for character in [0.0, 1.0, 2.0] {
                let (a, b) = (noise(9_600, 3), noise(9_600, 4));
                let (mut l, mut r) = (a.clone(), b.clone());
                build(sr, [1.0, 60.0, character, 0.0]).process(&mut l, &mut r);
                for i in 0..a.len() {
                    assert!((l[i] + r[i] - a[i] - b[i]).abs() < 2e-6, "{character} {i}");
                }
            }
        }
    }

    #[test]
    fn the_mono_sum_survives_a_change_of_character() {
        let input = noise(9_600, 5);
        let mut fx = StereoMaker::new(SR);
        let (mut l, mut r) = (input.clone(), input.clone());
        for (i, (l, r)) in l.chunks_mut(700).zip(r.chunks_mut(700)).enumerate() {
            fx.set_param(2, (i % 3) as f32);
            fx.set_param(0, (i % 2) as f32);
            fx.process(l, r);
        }
        for i in 0..input.len() {
            assert!((l[i] + r[i] - 2.0 * input[i]).abs() < 2e-6);
        }
    }

    #[test]
    fn full_width_makes_independent_sides_from_mono() {
        let input = noise(48_000, 6);
        for character in [0.0, 1.0, 2.0] {
            let at = |width: f32| similarity(&run([width, 20.0, character, 0.0], &input));
            assert!(at(0.0) > 0.999_9);
            // Aus der Breite b folgt (1 - b^2) / (1 + b^2).
            assert!((at(0.5) - 0.6).abs() < 0.05, "{character}: {}", at(0.5));
            assert!(at(1.0).abs() < 0.05, "{character}: {}", at(1.0));
        }
    }

    #[test]
    fn no_side_is_louder_and_no_octave_leans_far() {
        // Der Anteil beider Seiten in jeder Oktave bleibt nah beieinander.
        let input = noise(48_000, 7);
        for character in [0.0, 1.0, 2.0] {
            let [l, r] = run([0.6, 20.0, character, 0.0], &input);
            assert!(to_db(rms(&l) / rms(&r)).abs() < 0.5, "{character}");
            for hz in [250.0, 500.0, 1_000.0, 2_000.0, 4_000.0, 8_000.0] {
                let level = |x: &[f32]| {
                    let mut f = Biquad::new(SR, FilterKind::BandPass, hz, 1.4, 0.0);
                    rms(&x.iter().map(|v| f.process_sample(*v)).collect::<Vec<_>>())
                };
                let lean = to_db(level(&l) / level(&r));
                assert!(lean.abs() < 1.0, "{character} {hz}: {lean}");
            }
        }
    }

    #[test]
    fn the_artificial_side_has_every_frequency_at_the_same_level() {
        for character in [0.0, 1.0, 2.0] {
            for hz in [100.0, 330.0, 1_000.0, 3_300.0, 10_000.0] {
                let input = sine(hz, 24_000);
                let [l, r] = run([1.0, 20.0, character, 0.0], &input);
                let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
                let ratio = power_at(&side[14_400..], hz) / power_at(&input[14_400..], hz);
                assert!((10.0 * ratio.log10()).abs() < 0.1, "{character} {hz}");
            }
        }
    }

    #[test]
    fn below_the_mono_frequency_both_sides_are_equal() {
        let side = |hz: f32| {
            let input = sine(hz, 24_000);
            let [l, r] = run([1.0, 200.0, 0.0, 0.0], &input);
            let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
            to_db(rms(&side[12_000..]) / rms(&input[12_000..]))
        };
        assert!(side(60.0) < -40.0);
        assert!((side(200.0) + 3.0).abs() < 0.3);
        assert!(side(1_000.0).abs() < 0.1);
    }

    #[test]
    fn an_existing_side_stays() {
        let input = noise(9_600, 8);
        let (mut l, mut r) = (input.clone(), input.iter().map(|v| -v).collect::<Vec<_>>());
        build(SR, [1.0, 20.0, 1.0, 0.0]).process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn the_centre_has_no_latency() {
        let mut input = vec![0.0; 2_000];
        input[1_000] = 1.0;
        for character in [0.0, 1.0, 2.0] {
            let [l, r] = run([0.6, 120.0, character, 0.0], &input);
            let sum: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
            assert!((sum[1_000] - 1.0).abs() < 1e-6);
            assert!(l[..1_000].iter().all(|v| *v == 0.0));
        }
        assert_eq!(StereoMaker::new(SR).latency_samples(), 0);
    }

    #[test]
    fn defaults_keep_the_level() {
        let input = noise(24_000, 9);
        let out = run(PARAMS.map(|p| p.default), &input);
        for x in out {
            let change = to_db(rms(&x) / rms(&input));
            assert!((0.0..2.0).contains(&change), "{change}");
        }
    }

    #[test]
    fn reset_and_block_sizes_leave_no_trace() {
        for character in [0.0, 1.0, 2.0] {
            let values = [0.8, 90.0, character, -2.0];
            let input = noise(9_600, 10);
            let whole = run(values, &input);
            let mut fx = build(SR, [0.2, 400.0, 2.0 - character, 3.0]);
            let (mut l, mut r) = (input.clone(), noise(9_600, 11));
            fx.process(&mut l[..5_000], &mut r[..5_000]);
            values
                .iter()
                .enumerate()
                .for_each(|(i, v)| fx.set_param(i, *v));
            fx.process(&mut l[5_000..5_300], &mut r[5_000..5_300]);
            fx.reset();
            let (mut l, mut r) = (input.clone(), input);
            let mut at = 0;
            for len in [0, 1, 7, 2_048].into_iter().cycle() {
                let end = (at + len).min(l.len());
                fx.process(&mut l[at..end], &mut r[at..end]);
                at = end;
                if at == l.len() {
                    break;
                }
            }
            assert!([l, r] == whole, "{character}");
        }
    }
}
