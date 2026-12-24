//! Fuenf Baender mit Obertoenen und Breite auffrischen.
//!
//! Je Band ein Regler, der zweierlei zumischt. Erstens hebt eine Kompression nach oben leise
//! Stellen des Bandes an, bis 9 dB, laute kaum. Zweitens kommen gerade und ungerade Obertoene des
//! Bandes dazu, deren Klang nicht vom Pegel abhaengt.
//!
//! Die Anhebung laeuft ueber eine Reihe von Kuhschwanz Stufen 2. Ordnung, eine an jeder Grenze
//! zweier Baender. Jede traegt nur den Unterschied zwischen ihren Nachbarn. Heben alle Baender
//! gleich viel an, ist der Frequenzgang flach, und ohne Anhebung kommt der Eingang Bit fuer Bit
//! heraus. Latenz hat dieser Weg nicht.
//!
//! Die Obertoene entstehen daneben: Jedes Band geht gefiltert und durch seine Huellkurve geteilt
//! in ein Polynom dritten Grades und bekommt danach seinen Pegel zurueck. Ein Hochpass nimmt
//! Gleichanteil und Differenztoene heraus. Unter 88 kHz laufen die oberen drei Baender dafuer mit
//! doppelter Rate. Deren Filter verzoegern die Obertoene um rund 0,6 ms. Damit das mit dem Eingang
//! keinen Kamm ergibt, folgt der lineare Teil des Polynoms dem Signal: Er zieht genau so viel ab,
//! dass im Mittel kein Rest des Bandes selbst uebrig bleibt, nur Neues.
//!
//! Die Breite aendert nur die Seite (halbe Differenz), die Monosumme bleibt. Ueber 100 Prozent
//! waechst sie nur oberhalb von etwa 150 Hz, der Bass bleibt in der Mitte.

use super::amp::{Halfband, clean_input};
use super::util::{
    Knobs, Steps, aim, db_gain, follow, level_db, linked_peak, smoothstep, valid_rate,
};
use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef};
use std::f32::consts::{PI, SQRT_2, TAU};

const BANDS: usize = 5;
const WIDTH: usize = 5;
const OUTPUT: usize = 6;

/// Regler von [`Refresher`], die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 7] = [
    Param::percent("Bass", 0.25),
    Param::percent("Tiefmitten", 0.15),
    Param::percent("Mitten", 0.15),
    Param::percent("Präsenz", 0.25),
    Param::percent("Luft", 0.3),
    Param::linear("Breite", (0.0, 2.0), 1.1, Unit::Percent),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

/// Grenzen der Baender in Hz.
const EDGES: [f32; BANDS - 1] = [120.0, 500.0, 2_000.0, 6_000.0];
/// Groesste Anhebung eines Bandes in dB.
const MAX_LIFT_DB: f32 = 9.0;
/// Spitze eines Bandes, ab der die Anhebung nachlaesst, und Weg bis zum Rest von einem Drittel.
const LIFT_FROM_DB: f32 = -36.0;
const LIFT_SPAN_DB: f32 = 30.0;
/// Darunter wird nichts mehr angehoben, sonst kaeme das Grundrauschen hoch.
const QUIET_DB: f32 = -80.0;
const QUIET_SPAN_DB: f32 = 15.0;
/// Attack und Release der Anhebung je Band in Sekunden.
const TIMES: [(f32, f32); BANDS] = [
    (0.020, 0.200),
    (0.012, 0.150),
    (0.008, 0.120),
    (0.005, 0.100),
    (0.004, 0.080),
];
/// Abfall der Huellkurven je Band und ihre Glaettung in Sekunden.
const RELEASE_SECS: [f32; BANDS] = [0.080, 0.050, 0.040, 0.030, 0.030];
const SMOOTH_SECS: f32 = 0.002;
/// Luft zwischen Huellkurve und Spitze, damit die Teilung im Dauerton glatt bleibt.
const HEADROOM: f32 = 1.05;
/// Pegel der geraden und ungeraden Obertoene gegen das Band bei vollem Regler. Im Bass mehr, dort
/// hoert man sie sonst kaum.
const STRENGTH: [(f32, f32); BANDS] = [
    (0.30, 0.22),
    (0.16, 0.10),
    (0.14, 0.08),
    (0.18, 0.10),
    (0.22, 0.12),
];
/// Ab dieser Abtastrate braucht das Polynom keine doppelte Rate.
const FAST_SR: f32 = 88_000.0;
/// So viele Baender von unten kommen immer ohne doppelte Rate aus.
const PLAIN: usize = 2;
/// Zeit, ueber die der lineare Teil des Polynoms gemittelt wird.
const BALANCE_SECS: f32 = 0.05;
/// Ueber dieser Frequenz darf die Breite wachsen.
const WIDE_HZ: f32 = 150.0;

/// Zustandsfilter 2. Ordnung mit fester Eckfrequenz (Butterworth), liefert Tiefpass und Hochpass
/// zugleich.
#[derive(Clone, Copy)]
struct Split {
    a1: f32,
    a2: f32,
    a3: f32,
    z1: f32,
    z2: f32,
}

impl Split {
    fn new(sr: f32, hz: f32) -> Self {
        let g = (PI * hz.min(sr * 0.45) / sr).tan();
        let a1 = 1.0 / (1.0 + g * (g + SQRT_2));
        Self {
            a1,
            a2: g * a1,
            a3: g * g * a1,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn reset(&mut self) {
        (self.z1, self.z2) = (0.0, 0.0);
    }

    /// Tiefpass, Bandpass und Hochpass, ihre Summe ist der Eingang.
    fn run(&mut self, x: f32) -> (f32, f32, f32) {
        let v = x - self.z2;
        let band = self.a1 * self.z1 + self.a2 * v;
        let low = self.z2 + self.a2 * self.z1 + self.a3 * v;
        // Der Eingang ist begrenzt, die Werte bleiben also endlich.
        self.z1 = flush_denormal(2.0 * band - self.z1);
        self.z2 = flush_denormal(2.0 * low - self.z2);
        let band = SQRT_2 * band;
        (low, band, x - band - low)
    }

    /// Kuhschwanz: unter der Eckfrequenz 1, darueber `root * root`.
    fn shelf(&mut self, x: f32, root: f32) -> f32 {
        let (_, band, high) = self.run(x);
        // Als Abweichung vom Eingang, damit 1 ihn unveraendert laesst.
        x + (root - 1.0) * band + (root * root - 1.0) * high
    }
}

/// Obertoene eines Bandes in einem Kanal.
struct Maker {
    /// Hochpass nach dem Polynom.
    clean: Split,
    peak: f32,
    smooth: f32,
    /// Faktor des linearen Teils, 3 bei einem Sinus.
    linear: f32,
    /// Leistung des Bandes und dieselbe mit dem Quadrat des geteilten Signals gewichtet, zuerst
    /// seit dem letzten Schritt und dann geglaettet.
    sums: (f32, f32),
    means: (f32, f32),
}

impl Maker {
    fn new(sr: f32, band: usize) -> Self {
        let below = band.checked_sub(1).and_then(|i| EDGES.get(i));
        Self {
            clean: Split::new(sr, below.copied().unwrap_or(50.0)),
            peak: 0.0,
            smooth: 0.0,
            linear: 3.0,
            sums: (0.0, 0.0),
            means: (0.0, 0.0),
        }
    }

    fn reset(&mut self) {
        self.clean.reset();
        (self.peak, self.smooth, self.linear) = (0.0, 0.0, 3.0);
        (self.sums, self.means) = ((0.0, 0.0), (0.0, 0.0));
    }

    /// Ein Rechenschritt: stellt den linearen Teil nach.
    fn balance(&mut self, keep: f32) {
        let (power, weighted) = std::mem::take(&mut self.sums);
        self.means.0 = flush_denormal(self.means.0 * keep + power);
        self.means.1 = flush_denormal(self.means.1 * keep + weighted);
        if self.means.0 > 1e-12 {
            self.linear = 4.0 * self.means.1 / self.means.0;
        }
    }

    /// Obertoene zu `x`, mit den Anteilen `even` und `odd`.
    fn tick(&mut self, x: f32, (even, odd): (f32, f32), release: f32, smooth: f32) -> f32 {
        self.peak = flush_denormal(x.abs().max(self.peak * release));
        self.smooth = flush_denormal(self.smooth + (self.peak - self.smooth) * smooth);
        let size = (self.smooth * HEADROOM).max(x.abs());
        let made = if size < 1e-9 {
            0.0
        } else {
            // Der Betrag ist nie groesser als 1, fuer einen Sinus bleiben 2 f und 3 f.
            let n = x / size;
            let n2 = n * n;
            self.sums.0 += x * x;
            self.sums.1 += x * x * n2;
            size * (even * (2.0 * n2 - 1.0) + odd * (4.0 * n2 - self.linear) * n)
        };
        self.clean.run(made).2
    }
}

/// Zustand eines Kanals.
struct Channel {
    shelves: [Split; BANDS - 1],
    /// Teilen den Eingang der Obertoene, jede reicht den oberen Teil an die naechste weiter.
    splits: [Split; BANDS - 1],
    makers: [Maker; BANDS],
    double: Halfband,
}

impl Channel {
    fn new(sr: f32) -> Self {
        Self {
            shelves: EDGES.map(|hz| Split::new(sr, hz)),
            splits: std::array::from_fn(|i| Split::new(inner_rate(sr, i), EDGES[i])),
            makers: std::array::from_fn(|i| Maker::new(inner_rate(sr, i), i)),
            double: Halfband::new(32),
        }
    }

    fn reset(&mut self) {
        for s in self.shelves.iter_mut().chain(&mut self.splits) {
            s.reset();
        }
        self.makers.iter_mut().for_each(Maker::reset);
        self.double.reset();
    }
}

/// Rate, mit der die Obertoene eines Bandes entstehen.
fn inner_rate(sr: f32, band: usize) -> f32 {
    if sr < FAST_SR && band >= PLAIN {
        2.0 * sr
    } else {
        sr
    }
}

/// Obertoene der Baender eines Kanals fuer ein Sample.
fn shape(
    (splits, makers): (&mut [Split], &mut [Maker]),
    bands: &mut [Band],
    weights: &[(f32, f32)],
    x: f32,
) -> (f32, f32) {
    let (mut sum, mut rest) = (0.0, x);
    let mut splits = splits.iter_mut();
    for ((maker, band), weight) in makers.iter_mut().zip(bands).zip(weights) {
        // Ueber der letzten Grenze bleibt der ganze Rest.
        let source = match splits.next() {
            Some(split) => {
                let (low, _, high) = split.run(rest);
                rest = high;
                low
            }
            None => rest,
        };
        band.peak = band.peak.max(linked_peak(source, 0.0));
        sum += maker.tick(source, *weight, band.release, band.smooth);
    }
    (sum, rest)
}

struct Band {
    /// Spitze des Bandes seit dem letzten Schritt und ihre Huellkurve.
    peak: f32,
    env: f32,
    /// Anhebung ohne den Regler in dB.
    lift: f32,
    amount: Ramp,
    release: f32,
    smooth: f32,
}

/// Auffrischung in fuenf Baendern, siehe Moduldoku.
pub struct Refresher {
    sr: f32,
    steps: Steps,
    knobs: Knobs<7>,
    bands: [Band; BANDS],
    channels: [Channel; 2],
    /// Anhebung des tiefsten Bandes, sie gilt fuer das ganze Signal.
    base: Ramp,
    /// Wurzel aus dem Verhaeltnis der Anhebungen an jeder Grenze.
    roots: [Ramp; BANDS - 1],
    /// Abweichung der Breite von 1.
    width: Ramp,
    /// Tiefpass der Seite fuer den Bass, der in der Mitte bleibt.
    side_low: f32,
    side_k: f32,
    output: Ramp,
}

/// Anhebung eines Bandes mit der Spitze `db` bei vollem Regler.
fn lift_db(db: f32) -> f32 {
    let loud = smoothstep((db - LIFT_FROM_DB) / LIFT_SPAN_DB);
    let awake = smoothstep((db - QUIET_DB) / QUIET_SPAN_DB);
    MAX_LIFT_DB * awake * (1.0 - loud * 2.0 / 3.0)
}

impl Refresher {
    /// Baut den Effekt, hier wird allokiert.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, steps.rate(sr)),
            bands: std::array::from_fn(|i| Band {
                peak: 0.0,
                env: 0.0,
                lift: 0.0,
                amount: steps.ramp(0.0),
                release: 1.0 - coef(RELEASE_SECS[i], inner_rate(sr, i)),
                smooth: coef(SMOOTH_SECS, inner_rate(sr, i)),
            }),
            channels: [Channel::new(sr), Channel::new(sr)],
            base: steps.ramp(1.0),
            roots: [steps.ramp(1.0); BANDS - 1],
            width: steps.ramp(0.0),
            side_low: 0.0,
            side_k: 1.0 - (-TAU * WIDE_HZ / sr).exp(),
            output: steps.ramp(1.0),
        }
    }

    /// Ein Rechenschritt: Huellkurven, Anhebungen und Regler.
    fn step(&mut self) {
        let (_, jump) = self.knobs.advance();
        let rate = self.steps.rate(self.sr);
        let mut gains = [0.0; BANDS];
        for (i, ((band, (attack, release)), gain)) in
            self.bands.iter_mut().zip(TIMES).zip(&mut gains).enumerate()
        {
            let peak = std::mem::take(&mut band.peak);
            band.env = peak.max(flush_denormal(band.env * (1.0 - coef(0.05, rate))));
            let target = lift_db(level_db(band.env));
            follow(
                &mut band.lift,
                target,
                coef(attack, rate),
                coef(release, rate),
            );
            let amount = self.knobs.get(i);
            *gain = amount * band.lift;
            aim(&mut band.amount, amount, jump);
        }
        let keep = 1.0 - coef(BALANCE_SECS, rate);
        for maker in self.channels.iter_mut().flat_map(|ch| &mut ch.makers) {
            maker.balance(keep);
        }
        aim(&mut self.base, db_gain(gains[0]), jump);
        for (root, pair) in self.roots.iter_mut().zip(gains.windows(2)) {
            if let [below, above] = pair {
                aim(root, db_gain(0.5 * (above - below)), jump);
            }
        }
        aim(&mut self.width, self.knobs.get(WIDTH) - 1.0, jump);
        aim(&mut self.output, db_gain(self.knobs.get(OUTPUT)), jump);
    }

    /// Obertoene beider Kanaele fuer ein Sample. Misst nebenbei die Baender.
    fn harmonics(&mut self, input: [f32; 2]) -> [f32; 2] {
        let mut weights = STRENGTH;
        for ((even, odd), band) in weights.iter_mut().zip(&mut self.bands) {
            let amount = band.amount.tick();
            *even *= amount;
            *odd *= amount;
        }
        let double = self.sr < FAST_SR;
        let (low_weights, high_weights) = weights.split_at(PLAIN);
        let (low_bands, high_bands) = self.bands.split_at_mut(PLAIN);
        let mut out = [0.0; 2];
        for ((ch, x), out) in self.channels.iter_mut().zip(input).zip(&mut out) {
            let (low_splits, high_splits) = ch.splits.split_at_mut(PLAIN);
            let (low_makers, high_makers) = ch.makers.split_at_mut(PLAIN);
            let (low, rest) = shape((low_splits, low_makers), low_bands, low_weights, x);
            let mut upper = |x| {
                shape(
                    (&mut *high_splits, &mut *high_makers),
                    high_bands,
                    high_weights,
                    x,
                )
                .0
            };
            *out = low
                + if double {
                    let pair = ch.double.up(rest).map(&mut upper);
                    ch.double.down(pair)
                } else {
                    upper(rest)
                };
        }
        out
    }
}

impl Effect for Refresher {
    fn reset(&mut self) {
        self.channels.iter_mut().for_each(Channel::reset);
        for band in &mut self.bands {
            (band.peak, band.env, band.lift) = (0.0, 0.0, 0.0);
        }
        self.side_low = 0.0;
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
        for (l, r) in left.iter_mut().zip(right) {
            if self.steps.tick() {
                self.step();
            }
            let input = [clean_input(*l), clean_input(*r)];
            let made = self.harmonics(input);
            let base = self.base.tick();
            let mut out = input.map(|x| x * base);
            let roots: [f32; BANDS - 1] = std::array::from_fn(|i| self.roots[i].tick());
            for (y, (ch, made)) in out.iter_mut().zip(self.channels.iter_mut().zip(made)) {
                for (shelf, root) in ch.shelves.iter_mut().zip(roots) {
                    *y = shelf.shelf(*y, root);
                }
                *y += made;
            }
            let [a, b] = out;
            let side = 0.5 * (a - b);
            self.side_low = flush_denormal(self.side_low + self.side_k * (side - self.side_low));
            let width = self.width.tick();
            // Schmaler wirkt auf die ganze Seite, breiter nur ueber dem Bass.
            let low = if width > 0.0 { self.side_low } else { 0.0 };
            let more = width * (side - low);
            let output = self.output.tick();
            (*l, *r) = (sanitize((a + more) * output), sanitize((b - more) * output));
        }
    }
}

impl RackEffect for Refresher {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }
}

#[cfg(test)]
mod tests {
    use super::super::amp::tests::{default_level_change, render, scaled, tone_db};
    use super::super::tuner::probe;
    use super::super::util::probe::{assert_no_clicks, gain_at, tail_gain, tone};
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, sine, to_db};
    use std::f32::consts::FRAC_1_SQRT_2;

    /// Alle Baender auf `amount`, Breite neutral.
    fn refresher(sr: f32, amount: f32) -> Refresher {
        let mut fx = Refresher::new(sr);
        (0..BANDS).for_each(|i| fx.set_param(i, amount));
        fx.set_param(WIDTH, 1.0);
        fx
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Refresher::new(sr)));
    }

    #[test]
    fn no_knob_clicks() {
        checks::turn_every_knob(|| Box::new(Refresher::new(SR)));
        assert_no_clicks(|| refresher(SR, 0.0));
    }

    #[test]
    fn reset_equals_a_new_instance() {
        probe::check_reset(|| refresher(SR, 0.8));
    }

    #[test]
    fn neutral_returns_the_input_bit_for_bit_in_any_block() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = refresher(sr, 0.0);
            let (x, y) = (noise(6_000, 5), noise(6_000, 8));
            let (mut l, mut r) = (x.clone(), y.clone());
            let mut at = 0;
            for len in [0, 1, 7, 2_048, 3_944] {
                fx.process(&mut l[at..at + len], &mut r[at..at + len]);
                at += len;
            }
            assert!(l == x && r == y, "{sr}");
        }
    }

    #[test]
    fn all_knobs_alike_stay_flat_over_every_edge() {
        // Dichtes Signal, alle Baender arbeiten zugleich. Kein Oberton faellt auf einen Ton.
        let hz = [
            40.0, 92.0, 124.0, 164.0, 252.0, 388.0, 508.0, 708.0, 1_028.0, 1_532.0, 2_012.0,
            2_836.0, 4_052.0, 6_044.0, 8_596.0, 13_148.0,
        ];
        let mut x = vec![0.0; 24_000];
        for (i, f) in hz.into_iter().enumerate() {
            for (n, v) in x.iter_mut().enumerate() {
                *v += 0.002 * (TAU * ((f * n as f32 / SR) % 1.0) + i as f32).sin();
            }
        }
        let y = render(&mut refresher(SR, 1.0), &x);
        let gains = hz.map(|f| gain_at(&x, &y, f));
        println!("{gains:.1?}");
        let (low, high) = gains
            .iter()
            .fold((f32::MAX, f32::MIN), |(a, b), g| (a.min(*g), b.max(*g)));
        assert!(high - low < 2.0 && low > 5.0, "{gains:?}");
    }

    #[test]
    fn quiet_tones_come_up_evenly_and_loud_ones_hardly() {
        for hz in [50.0, 250.0, 1_000.0, 3_500.0, 9_000.0] {
            let lift = |db| {
                let x = tone(hz, db, 24_000);
                tail_gain(&x, &render(&mut refresher(SR, 1.0), &x))
            };
            let (quiet, loud) = (lift(-45.0), lift(-6.0));
            println!("{hz}: {quiet:.1} dB leise, {loud:.1} dB laut");
            assert!((7.0..10.5).contains(&quiet), "{hz}: {quiet}");
            assert!((1.5..5.5).contains(&loud), "{hz}: {loud}");
        }
        // Grundrauschen bleibt unten.
        let x = scaled(&noise(24_000, 3), 3e-5);
        assert!(tail_gain(&x, &render(&mut refresher(SR, 1.0), &x)) < 1.0);
    }

    #[test]
    fn each_knob_works_in_its_own_band() {
        let centers = [50.0, 250.0, 1_000.0, 3_500.0, 12_000.0];
        for (i, own) in centers.into_iter().enumerate() {
            let lift = |hz| {
                let mut fx = refresher(SR, 0.0);
                fx.set_param(i, 1.0);
                let x = tone(hz, -30.0, 19_200);
                tail_gain(&x, &render(&mut fx, &x))
            };
            assert!(lift(own) > 5.0, "{i}: {}", lift(own));
            for (k, other) in centers.into_iter().enumerate() {
                if k.abs_diff(i) >= 2 {
                    assert!(lift(other).abs() < 1.0, "{i} {other}: {}", lift(other));
                }
            }
        }
    }

    #[test]
    fn knobs_add_harmonics_at_any_level() {
        for (i, hz) in [50.0, 250.0, 1_000.0, 3_500.0].into_iter().enumerate() {
            let harmonics = |amount, level| {
                let mut fx = refresher(SR, 0.0);
                fx.set_param(i, amount);
                let out = render(&mut fx, &scaled(&sine(hz, 9_600), level));
                [2.0, 3.0].map(|n| tone_db(&out, n * hz, hz))
            };
            assert!(harmonics(0.0, 0.3).iter().all(|db| *db < -90.0));
            for (loud, quiet) in harmonics(1.0, 0.3).into_iter().zip(harmonics(1.0, 0.01)) {
                assert!((-35.0..-8.0).contains(&loud), "{hz}: {loud}");
                assert!((loud - quiet).abs() < 8.0, "{hz}: {loud} {quiet}");
            }
        }
    }

    #[test]
    fn harmonics_carry_no_copy_of_the_input_that_could_comb() {
        let x = noise(48_000, 4);
        let mut fx = refresher(SR, 1.0);
        let made: Vec<f32> = x
            .iter()
            .map(|v| {
                if fx.steps.tick() {
                    fx.step();
                }
                fx.harmonics([*v, *v])[0]
            })
            .collect();
        // Uebertragung vom Eingang zu den Obertoenen aus der Kreuzkorrelation. Was hier uebrig
        // ist, kommt verzoegert zum Eingang dazu und macht dessen Frequenzgang wellig.
        let from = 9_600;
        let power: f32 = x[from..].iter().map(|v| v * v).sum();
        let taps: Vec<f32> = (0..96)
            .map(|lag| {
                let past = &x[from - lag..x.len() - lag];
                let sum: f32 = made[from..].iter().zip(past).map(|(a, b)| a * b).sum();
                sum / power
            })
            .collect();
        let most = (1..200)
            .map(|k| {
                let w = TAU * k as f32 * 100.0 / SR;
                let sum = taps.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, t)| {
                    let (s, c) = (w * i as f32).sin_cos();
                    (a + t * c, b + t * s)
                });
                f32::hypot(sum.0, sum.1)
            })
            .fold(0.0, f32::max);
        println!("groesster linearer Anteil {most:.3}");
        assert!(most < 0.06, "{most}");
    }

    #[test]
    fn harmonics_do_not_alias() {
        for hz in [7_300.0, 9_700.0, 13_300.0] {
            let out = render(&mut refresher(SR, 1.0), &scaled(&sine(hz, 14_400), 0.25));
            let worst = (1..180)
                .map(|k| k as f32 * 100.0)
                .filter(|f| f % hz != 0.0)
                .map(|f| tone_db(&out, f, hz))
                .fold(f32::MIN, f32::max);
            println!("{hz}: {worst:.1} dB");
            assert!(worst < -55.0, "{hz}: {worst}");
        }
    }

    #[test]
    fn width_keeps_the_mono_sum_and_leaves_the_bass_centered() {
        let run = |width, hz| {
            let mut fx = refresher(SR, 0.0);
            fx.set_param(WIDTH, width);
            let mut l = scaled(&sine(hz, 9_600), 0.3);
            let mut r = scaled(&l, 0.4);
            let mono: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a + b).collect();
            fx.process(&mut l, &mut r);
            for ((a, b), m) in l.iter().zip(&r).zip(&mono) {
                assert!((a + b - m).abs() < 1e-6);
            }
            let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
            to_db(rms(&side[4_800..]) / (0.18 * FRAC_1_SQRT_2))
        };
        assert!((run(2.0, 2_000.0) - 6.0).abs() < 0.2);
        assert!(run(2.0, 40.0) < 1.0);
        assert!(run(0.0, 40.0) < -80.0 && run(0.0, 2_000.0) < -80.0);
    }

    #[test]
    fn the_default_is_fresh_but_not_much_louder() {
        let change = default_level_change(&mut Refresher::new(SR));
        println!("{change:.1} dB");
        assert!((0.0..3.0).contains(&change), "{change}");
    }

    #[test]
    fn nothing_is_delayed() {
        super::super::util::probe::assert_no_latency(&mut Refresher::new(SR));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Refresher::new(sr)));
    }
}
