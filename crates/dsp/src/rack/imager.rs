//! Breite des Stereobilds, getrennt fuer Tiefen und Hoehen.
//!
//! Verfahren: Aus Links und Rechts werden Mitte (halbe Summe) und Seite (halbe Differenz). Nur
//! die Seite wird bearbeitet, die Mitte laeuft unveraendert durch. Deshalb bleibt die
//! Monosumme bei jeder Einstellung genau erhalten, nur der Ausgangspegel wirkt auf sie.
//!
//! Ein Tiefpass teilt die Seite an der Trennfrequenz, die Hoehen sind der Rest zum Ganzen. Bei
//! gleicher Breite beider Teile ergibt die Summe wieder die urspruengliche Seite, ohne
//! Phasendrehung. Der Uebergang ist dafuer sanft (6 dB je Oktave auf der Seite der Hoehen).
//!
//! Die Drehung gibt einen Anteil der Mitte auf die Seite. Eine echte Drehung der Ebene wuerde
//! die Monosumme aendern, diese Scherung tut es nicht. Bei 45 Grad liegt eine mittige Quelle
//! ganz auf einer Seite, dort 6 dB lauter, die Summe ist dieselbe.
//!
//! Unterhalb der Mono Frequenz nimmt ein Hochpass vierter Ordnung die Seite weg, nach Breite
//! und Drehung. Ganz links (20 Hz) ist er aus.

use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, ramp_len};

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 6] = [
    Param::linear("Breite tief", (0.0, 2.0), 1.0, Unit::Percent),
    Param::linear("Breite hoch", (0.0, 2.0), 1.3, Unit::Percent),
    Param::log("Trennung", (100.0, 8_000.0), 600.0, Unit::Hz),
    Param::linear("Drehung", (-45.0, 45.0), 0.0, Unit::None),
    Param::log("Mono unter", (20.0, 500.0), 100.0, Unit::Hz),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

/// Dauer der Uebergaenge in Sekunden.
const GLIDE_SECS: f32 = 0.02;
/// Bis zu dieser Frequenz ist der Mono Bereich aus.
const MONO_OFF_HZ: f32 = 20.5;
/// Guete der beiden Stufen eines Butterworth Filters vierter Ordnung.
const BUTTER4_Q: [f32; 2] = [0.541_2, 1.306_6];
/// Eingang wird begrenzt, damit nichts ueberlaeuft.
const INPUT_LIMIT: f32 = 1_000.0;

/// Stereobild Effekt.
pub struct Imager {
    values: [f32; PARAMS.len()],
    primed: bool,
    low_width: Ramp,
    high_width: Ramp,
    rotation: Ramp,
    mono: Ramp,
    output: Ramp,
    split: Biquad,
    cut: [Biquad; 2],
}

impl Imager {
    /// Baut den Effekt mit den Vorgaben der Tabelle.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let values = PARAMS.map(|p| p.default);
        let len = ramp_len(GLIDE_SECS, sample_rate);
        let mut fx = Self {
            values,
            primed: false,
            low_width: Ramp::new(1.0, len),
            high_width: Ramp::new(1.0, len),
            rotation: Ramp::new(0.0, len),
            mono: Ramp::new(0.0, len),
            output: Ramp::new(1.0, len),
            split: Biquad::new(sample_rate, FilterKind::LowPass, values[2], 0.5, 0.0),
            cut: BUTTER4_Q
                .map(|q| Biquad::new(sample_rate, FilterKind::HighPass, values[4], q, 0.0)),
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [low, high, split, angle, mono, output] = self.values;
        self.low_width.set_target(low);
        self.high_width.set_target(high);
        self.rotation.set_target(angle.to_radians().tan());
        self.mono
            .set_target(if mono > MONO_OFF_HZ { 1.0 } else { 0.0 });
        self.output.set_target(10.0f32.powf(output / 20.0));
        self.split.set_params(split, 0.5, 0.0);
        for (f, q) in self.cut.iter_mut().zip(BUTTER4_Q) {
            f.set_params(mono, q, 0.0);
        }
        if !self.primed {
            self.snap();
        }
    }

    fn snap(&mut self) {
        for r in [
            &mut self.low_width,
            &mut self.high_width,
            &mut self.rotation,
            &mut self.mono,
            &mut self.output,
        ] {
            r.snap();
        }
        self.split.snap();
        self.cut.iter_mut().for_each(Biquad::snap);
    }
}

impl Effect for Imager {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.split.reset();
        self.cut.iter_mut().for_each(Biquad::reset);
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
            let in_l = sanitize(*l).clamp(-INPUT_LIMIT, INPUT_LIMIT);
            let in_r = sanitize(*r).clamp(-INPUT_LIMIT, INPUT_LIMIT);
            let mid = 0.5 * (in_l + in_r);
            let side = 0.5 * (in_l - in_r);
            let low = self.split.process_sample(side);
            let (low_width, high_width) = (self.low_width.tick(), self.high_width.tick());
            // Bei gleicher Breite faellt der Tiefpass heraus.
            let wide = side * high_width + low * (low_width - high_width);
            let turned = wide + mid * self.rotation.tick();
            let cut = self.cut.iter_mut().fold(turned, |v, f| f.process_sample(v));
            let side = turned + (cut - turned) * self.mono.tick();
            let out = self.output.tick();
            *l = sanitize((mid + side) * out);
            *r = sanitize((mid - side) * out);
        }
    }
}

impl RackEffect for Imager {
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

/// Dreht jeden Regler mitten im Ton von unten nach oben und zurueck. Der Ausgang darf dabei weder
/// springen noch viel lauter werden, als es alte und neue Stellung im Dauerton sind. Die Haelfte
/// mehr ist erlaubt, weil Stellungen dazwischen selbst lauter sein koennen. Die Toene liegen bei
/// 100 Hz und, bei Reglern in Hertz, auf beiden Enden des Reglers.
#[cfg(test)]
pub(super) fn turn_every_knob(build: impl Fn() -> Box<dyn RackEffect>) {
    use super::Map;
    use crate::testutil::{max_step, sine};
    const TURN: usize = 7_200;
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    for (index, p) in build().params().iter().enumerate() {
        let mut freqs = vec![100.0];
        if p.unit == Unit::Hz && p.min >= 20.0 {
            freqs.extend([p.min.max(50.0), p.max.min(8_000.0)]);
        }
        for freq in freqs {
            for (from, to) in [(p.min, p.max), (p.max, p.min)] {
                let mut fx = build();
                fx.set_param(index, from);
                let mut l: Vec<f32> = sine(freq, 14_400).iter().map(|v| v * 0.3).collect();
                // Ungleiche Seiten, damit auch Regler fuer die Breite etwas zu tun haben.
                let mut r: Vec<f32> = l.iter().map(|v| v * 0.5).collect();
                let dry = (max_step(&l), peak(&l));
                fx.process(&mut l[..TURN], &mut r[..TURN]);
                fx.set_param(index, to);
                fx.process(&mut l[TURN..], &mut r[TURN..]);
                let (before, after) = (&l[4_800..TURN], &l[12_000..]);
                let step = max_step(before).max(max_step(after)).max(dry.0);
                let mut top = peak(before).max(peak(after)).max(dry.1);
                let (moved, loud) = (max_step(&l[TURN - 1..]), peak(&l[TURN..]));
                if loud >= 1.5 * top {
                    // Vielleicht ist eine Stellung dazwischen selbst so laut.
                    for part in [0.2f32, 0.4, 0.6, 0.8] {
                        let mut fx = build();
                        fx.set_param(
                            index,
                            match p.map {
                                Map::Log => p.min * (p.max / p.min).powf(part),
                                _ => p.min + (p.max - p.min) * part,
                            },
                        );
                        let mut l: Vec<f32> = sine(freq, 14_400).iter().map(|v| v * 0.3).collect();
                        let mut r: Vec<f32> = l.iter().map(|v| v * 0.5).collect();
                        fx.process(&mut l, &mut r);
                        top = top.max(peak(&l[4_800..]));
                    }
                }
                assert!(
                    moved < 1.5 * step + 0.002 && loud < 1.5 * top,
                    "{} {from} auf {to} bei {freq} Hz: Sprung {moved} statt {step}, Spitze {loud} statt {top}",
                    p.name
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> Imager {
        let mut fx = Imager::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    const NEUTRAL: [f32; PARAMS.len()] = [1.0, 1.0, 600.0, 0.0, 20.0, 0.0];

    /// Verstaerkung der Seite in dB bei `freq`.
    fn side_db(values: [f32; PARAMS.len()], freq: f32) -> f32 {
        let input = sine(freq, 24_000);
        let mut l = input.clone();
        let mut r: Vec<f32> = input.iter().map(|v| -v).collect();
        build(values).process(&mut l, &mut r);
        let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
        to_db(rms(&side[12_000..]) / rms(&input[12_000..]))
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Imager::new(sr)));
    }

    #[test]
    fn neutral_settings_change_nothing() {
        let (a, b) = (noise(9_600, 1), noise(9_600, 2));
        let (mut l, mut r) = (a.clone(), b.clone());
        build(NEUTRAL).process(&mut l, &mut r);
        for (x, y) in l.iter().chain(&r).zip(a.iter().chain(&b)) {
            assert!((x - y).abs() < 1e-6);
        }
    }

    #[test]
    fn the_mono_sum_survives_every_width_rotation_and_mono_range() {
        for values in [
            [0.0, 2.0, 900.0, 45.0, 200.0, 0.0],
            [2.0, 0.0, 300.0, -30.0, 20.0, 0.0],
            [1.7, 0.4, 5_000.0, 10.0, 500.0, 0.0],
        ] {
            let (a, b) = (noise(9_600, 3), noise(9_600, 4));
            let (mut l, mut r) = (a.clone(), b.clone());
            build(values).process(&mut l, &mut r);
            for i in 0..a.len() {
                assert!((l[i] + r[i] - a[i] - b[i]).abs() < 2e-6, "{values:?} {i}");
            }
        }
    }

    #[test]
    fn low_and_high_width_act_on_their_own_range() {
        let values = [0.5, 2.0, 600.0, 0.0, 20.0, 0.0];
        // Der sanfte Uebergang wirkt bei 40 Hz noch mit knapp 1 dB.
        assert!((side_db(values, 40.0) + 6.0).abs() < 1.0);
        assert!((side_db(values, 9_000.0) - 6.0).abs() < 0.3);
    }

    #[test]
    fn below_the_mono_frequency_the_side_is_gone() {
        let values = [1.0, 1.0, 600.0, 0.0, 120.0, 0.0];
        assert!(side_db(values, 40.0) < -36.0);
        assert!((side_db(values, 120.0) + 3.0).abs() < 0.3);
        assert!(side_db(values, 1_000.0).abs() < 0.1);
    }

    #[test]
    fn full_rotation_puts_the_centre_on_one_side() {
        let input = sine(440.0, 4_800);
        for (angle, loud_left) in [(45.0, true), (-45.0, false)] {
            let (mut l, mut r) = (input.clone(), input.clone());
            build([1.0, 1.0, 600.0, angle, 20.0, 0.0]).process(&mut l, &mut r);
            let (loud, quiet) = if loud_left { (&l, &r) } else { (&r, &l) };
            assert!(rms(quiet) < 1e-5 && rms(loud) > 1.0);
        }
    }

    #[test]
    fn defaults_keep_the_level() {
        let (mut l, mut r) = (noise(24_000, 5), noise(24_000, 6));
        let before = rms(&l);
        Imager::new(SR).process(&mut l, &mut r);
        assert!(to_db(rms(&l) / before).abs() < 3.0);
    }

    #[test]
    fn changes_glide() {
        let input = sine(100.0, 9_600);
        let out = run_with_change(&mut build(NEUTRAL), &input, 4_920, |fx| {
            fx.set_param(3, 45.0);
            fx.set_param(5, -12.0);
        });
        assert!(max_step(&out) < 0.03, "{}", max_step(&out));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        turn_every_knob(|| Box::new(Imager::new(SR)));
    }
}
