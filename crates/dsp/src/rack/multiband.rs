//! Kompressor mit vier Baendern.
//!
//! Drei Linkwitz-Riley Weichen 4. Ordnung (je zwei Butterworth Biquads) teilen das Signal als
//! Baum: erst an der mittleren Trennfrequenz, dann jede Haelfte noch einmal. Tief und Hochpass
//! einer Weiche ergeben zusammen einen Allpass 2. Ordnung. Jede Haelfte laeuft deshalb zusaetzlich
//! durch den Allpass der Weiche, die nur die andere Haelfte teilt. So haben alle Baender dieselbe
//! Phase und ihre Summe hat einen flachen Frequenzgang.
//!
//! Je Band misst ein Spitzen Detektor den lauteren Kanal, eine Kennlinie mit weichem Knie macht
//! daraus eine Absenkung in dB, die mit Zeiten passend zur Tonlage des Bandes geglaettet wird.
//! Gerechnet wird das in festen Schritten von etwa 0,3 ms, dazwischen gleitet die Verstaerkung
//! linear. Der Mix mischt mit der unbearbeiteten Summe derselben Baender, die Phase passt also
//! immer. Die Latenz ist 0.

use super::util::{
    Knobs, Steps, aim, compress_db, db_gain, follow, level_db, linked_peak, valid_rate,
};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef};
use std::f32::consts::FRAC_1_SQRT_2;

const BANDS: usize = 4;
const THRESHOLD: usize = 3;
const GAIN: usize = 7;
const RATIO: usize = 11;
const SPEED: usize = 12;
const MIX: usize = 13;

const KNEE_DB: f32 = 6.0;
/// Attack und Release je Band in Sekunden, tiefe Baender brauchen laenger.
const TIMES: [(f32, f32); BANDS] = [
    (0.030, 0.250),
    (0.015, 0.180),
    (0.008, 0.120),
    (0.004, 0.080),
];
/// Abfallzeit der Detektoren in Sekunden.
const DETECTOR_SECS: [f32; BANDS] = [0.040, 0.015, 0.008, 0.005];
/// Mindestabstand zweier Trennfrequenzen als Faktor.
const MIN_SPACING: f32 = 1.5;

const fn threshold(name: &'static str, default: f32) -> Param {
    Param::linear(name, (-60.0, 0.0), default, Unit::Db)
}

const fn gain(name: &'static str, default: f32) -> Param {
    Param::linear(name, (-12.0, 12.0), default, Unit::Db)
}

/// Regler von [`Multiband`].
pub const PARAMS: [Param; 14] = [
    Param::log("Trenn 1", (40.0, 500.0), 120.0, Unit::Hz),
    Param::log("Trenn 2", (300.0, 4_000.0), 1_000.0, Unit::Hz),
    Param::log("Trenn 3", (2_000.0, 16_000.0), 5_000.0, Unit::Hz),
    threshold("1 Schwelle", -20.0),
    threshold("2 Schwelle", -20.0),
    threshold("3 Schwelle", -22.0),
    threshold("4 Schwelle", -26.0),
    gain("1 Gain", 2.0),
    gain("2 Gain", 2.0),
    gain("3 Gain", 2.0),
    gain("4 Gain", 2.0),
    Param::log("Ratio", (1.0, 20.0), 2.0, Unit::None),
    Param::log("Tempo", (0.25, 4.0), 1.0, Unit::None),
    Param::percent("Mix", 1.0),
];

/// Eine Weiche: Tiefpass und Hochpass 4. Ordnung.
struct Split {
    low: [Biquad; 2],
    high: [Biquad; 2],
}

impl Split {
    fn new(sr: f32, hz: f32) -> Self {
        let filter = |kind| Biquad::new(sr, kind, hz, FRAC_1_SQRT_2, 0.0);
        Self {
            low: [filter(FilterKind::LowPass), filter(FilterKind::LowPass)],
            high: [filter(FilterKind::HighPass), filter(FilterKind::HighPass)],
        }
    }

    fn run(&mut self, x: f32) -> (f32, f32) {
        let pass = |pair: &mut [Biquad; 2]| pair.iter_mut().fold(x, |v, f| f.process_sample(v));
        (pass(&mut self.low), pass(&mut self.high))
    }

    fn filters(&mut self) -> impl Iterator<Item = &mut Biquad> {
        self.low.iter_mut().chain(&mut self.high)
    }
}

/// Der Baum aus drei Weichen fuer einen Kanal, mit den Allpaessen fuer den Phasenausgleich.
struct Tree {
    splits: [Split; 3],
    /// Allpass der oberen Weiche fuer die tiefe Haelfte, der unteren fuer die hohe.
    low_fix: Biquad,
    high_fix: Biquad,
}

impl Tree {
    fn new(sr: f32, [f1, f2, f3]: [f32; 3]) -> Self {
        let fix = |hz| Biquad::new(sr, FilterKind::AllPass, hz, FRAC_1_SQRT_2, 0.0);
        Self {
            splits: [f1, f2, f3].map(|hz| Split::new(sr, hz)),
            low_fix: fix(f3),
            high_fix: fix(f1),
        }
    }

    fn set(&mut self, [f1, f2, f3]: [f32; 3], jump: bool) {
        let [s1, s2, s3] = &mut self.splits;
        let tune = |f: &mut Biquad, hz| {
            f.set_params(hz, FRAC_1_SQRT_2, 0.0);
            if jump {
                f.snap();
            }
        };
        s1.filters().for_each(|f| tune(f, f1));
        s2.filters().for_each(|f| tune(f, f2));
        s3.filters().for_each(|f| tune(f, f3));
        tune(&mut self.low_fix, f3);
        tune(&mut self.high_fix, f1);
    }

    fn run(&mut self, x: f32) -> [f32; BANDS] {
        let [s1, s2, s3] = &mut self.splits;
        let (low, high) = s2.run(x);
        let (b1, b2) = s1.run(self.low_fix.process_sample(low));
        let (b3, b4) = s3.run(self.high_fix.process_sample(high));
        [b1, b2, b3, b4]
    }
}

#[derive(Clone, Copy)]
struct Band {
    /// Spitze seit dem letzten Schritt.
    peak: f32,
    env: f32,
    /// Absenkung in dB, 0 oder negativ.
    reduction: f32,
    gain: Ramp,
}

/// Kompressor mit vier Baendern.
pub struct Multiband {
    sr: f32,
    steps: Steps,
    knobs: Knobs<14>,
    trees: [Tree; 2],
    bands: [Band; BANDS],
}

impl Multiband {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        let knobs = Knobs::new(&PARAMS, steps.rate(sr));
        let freqs = crossovers(&knobs);
        let band = Band {
            peak: 0.0,
            env: 0.0,
            reduction: 0.0,
            gain: steps.ramp(1.0),
        };
        Self {
            sr,
            steps,
            knobs,
            trees: [Tree::new(sr, freqs), Tree::new(sr, freqs)],
            bands: [band; BANDS],
        }
    }

    fn restart(&mut self, sr: f32) {
        let mut next = Self::new(sr);
        next.knobs.restart(&self.knobs);
        *self = next;
    }

    /// Ein Rechenschritt: Regler, Detektoren und Verstaerkungen.
    fn step(&mut self) {
        let (moved, jump) = self.knobs.advance();
        if moved {
            let freqs = crossovers(&self.knobs);
            for tree in &mut self.trees {
                tree.set(freqs, jump);
            }
        }
        let rate = self.steps.rate(self.sr);
        let (ratio, mix) = (self.knobs.get(RATIO), self.knobs.get(MIX));
        let speed = self.knobs.get(SPEED).max(0.1);
        for (i, ((band, (attack, release)), decay)) in self
            .bands
            .iter_mut()
            .zip(TIMES)
            .zip(DETECTOR_SECS)
            .enumerate()
        {
            let peak = std::mem::take(&mut band.peak);
            band.env = peak.max(flush_denormal(band.env * (1.0 - coef(decay, rate))));
            let over = level_db(band.env) - self.knobs.get(THRESHOLD + i);
            let target = compress_db(over, ratio, KNEE_DB);
            let (down, up) = (coef(attack / speed, rate), coef(release / speed, rate));
            follow(&mut band.reduction, target, down, up);
            let wet = db_gain(band.reduction + self.knobs.get(GAIN + i));
            aim(&mut band.gain, 1.0 + mix * (wet - 1.0), jump);
        }
    }
}

/// Die drei Trennfrequenzen, immer aufsteigend und mit etwas Abstand.
fn crossovers(knobs: &Knobs<14>) -> [f32; 3] {
    let f1 = knobs.get(0);
    let f2 = knobs.get(1).max(f1 * MIN_SPACING);
    [f1, f2, knobs.get(2).max(f2 * MIN_SPACING)]
}

impl Effect for Multiband {
    fn reset(&mut self) {
        self.restart(self.sr);
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if let Some(sr) = valid_rate(sr) {
            self.restart(sr);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            if self.steps.tick() {
                self.step();
            }
            let [tree_l, tree_r] = &mut self.trees;
            let (bands_l, bands_r) = (tree_l.run(*l), tree_r.run(*r));
            let (mut out_l, mut out_r) = (0.0, 0.0);
            for ((band, bl), br) in self.bands.iter_mut().zip(bands_l).zip(bands_r) {
                band.peak = band.peak.max(linked_peak(bl, br));
                let gain = band.gain.tick();
                out_l += bl * gain;
                out_r += br * gain;
            }
            (*l, *r) = (sanitize(out_l), sanitize(out_r));
        }
    }
}

impl RackEffect for Multiband {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn reduction_db(&self) -> Option<f32> {
        let deepest = self.bands.iter().fold(0.0f32, |m, b| m.min(b.reduction));
        Some(-deepest)
    }
}

#[cfg(test)]
mod tests {
    use super::super::util::probe::{self, assert_no_clicks, run, secs, tail_gain, tone};
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, power_at, rms, to_db};

    fn neutral() -> Multiband {
        let mut m = Multiband::new(SR);
        m.set_param(RATIO, 1.0);
        for band in 0..BANDS {
            m.set_param(GAIN + band, 0.0);
        }
        m
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Multiband::new(sr)));
    }

    #[test]
    fn knobs_do_not_click() {
        assert_no_clicks(|| Multiband::new(SR));
    }

    #[test]
    fn neutral_bands_sum_to_a_flat_response() {
        for freqs in [
            [120.0, 1_000.0, 5_000.0],
            [40.0, 300.0, 2_000.0],
            [500.0, 750.0, 16_000.0],
        ] {
            let mut m = neutral();
            for (i, f) in freqs.into_iter().enumerate() {
                m.set_param(i, f);
            }
            // Impulsantwort: ihr Betrag ist auf der ganzen Achse 1, auch an den Weichen.
            let mut input = vec![0.0; secs(0.5)];
            input[0] = 0.5;
            let out = run(&mut m, &input);
            for f in [
                30.0, 40.0, 80.0, 120.0, 300.0, 500.0, 1_000.0, 2_500.0, 5_000.0, 16_000.0,
            ] {
                let db = to_db((power_at(&out, f) / power_at(&input, f)).sqrt());
                assert!(db.abs() < 0.05, "{f} Hz {freqs:?}: {db}");
            }
        }
    }

    #[test]
    fn nothing_arrives_early_and_the_highs_pass_at_once() {
        let mut input = vec![0.0; 2_000];
        input[1_000] = 0.5;
        let out = run(&mut neutral(), &input);
        assert!(out[..1_000].iter().all(|v| *v == 0.0));
        assert!(out[1_000].abs() > 0.05, "{}", out[1_000]);
        assert_eq!(neutral().latency_samples(), 0);
    }

    #[test]
    fn only_the_loud_band_is_reduced() {
        let mut m = neutral();
        m.set_param(RATIO, 4.0);
        // Der tiefe Ton liegt weit unter der Weiche und kommt nur in Band 1 an.
        m.set_param(0, 250.0);
        for band in 0..BANDS {
            m.set_param(THRESHOLD + band, -20.0);
        }
        let n = secs(1.0);
        let input: Vec<f32> = tone(60.0, -4.0, n)
            .iter()
            .zip(tone(2_500.0, -30.0, n))
            .map(|(a, b)| a + b)
            .collect();
        let out = run(&mut m, &input);
        let low = probe::gain_at(&input, &out, 60.0);
        let mid = probe::gain_at(&input, &out, 2_500.0);
        // 16 dB ueber der Schwelle bei 4:1 sind 12 dB Absenkung.
        assert!((low + 12.0).abs() < 1.5, "{low}");
        assert!(mid.abs() < 0.3, "{mid}");
    }

    #[test]
    fn band_gain_and_mix_work() {
        let mut m = neutral();
        m.set_param(GAIN + 1, 6.0);
        assert!((gain_db_at(&mut m, 350.0) - 6.0).abs() < 0.2);
        let mut m = neutral();
        m.set_param(GAIN + 1, 6.0);
        m.set_param(MIX, 0.0);
        assert!(gain_db_at(&mut m, 350.0).abs() < 0.05);
    }

    #[test]
    fn a_higher_speed_reacts_faster() {
        let early = |speed| {
            let mut m = neutral();
            m.set_param(RATIO, 8.0);
            m.set_param(SPEED, speed);
            let input = tone(400.0, -4.0, secs(0.02));
            tail_gain(&input, &run(&mut m, &input))
        };
        assert!(early(4.0) < early(0.25) - 3.0);
    }

    #[test]
    fn default_keeps_the_level() {
        let input = tone(400.0, -14.0, secs(0.8));
        let db = tail_gain(&input, &run(&mut Multiband::new(SR), &input));
        assert!(db.abs() < 3.0, "{db}");
        // Breites Material, dessen Hoehen wie in Musik abfallen: Rauschen durch mehrere Tiefpaesse
        // 1. Ordnung, auf einen Effektivwert von -16 dB gebracht.
        let mut state = [0.0f32; 4];
        let pink: Vec<f32> = crate::testutil::noise(secs(0.8), 3)
            .into_iter()
            .map(|x| {
                let ks = [0.01, 0.05, 0.25, 1.0];
                state.iter_mut().zip(ks).fold(0.0, |sum, (z, k)| {
                    *z += k * (x - *z);
                    sum + *z
                })
            })
            .collect();
        let input = probe::scaled(&pink, -16.0 - to_db(rms(&pink)));
        let db = tail_gain(&input, &run(&mut Multiband::new(SR), &input));
        assert!(db.abs() < 3.0, "{db}");
    }
}
