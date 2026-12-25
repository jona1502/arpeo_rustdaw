//! Kompressor mit den Kennlinien alter Studiogeraete.
//!
//! Vier Bauarten teilen sich einen Rechenweg und unterscheiden sich in der Tabelle `MODELS`:
//!
//! * Opto: weites Knie, gemaechlicher Anstieg. Etwa die Haelfte der Absenkung geht schnell
//!   zurueck, der Rest ueber Sekunden, und zwar nur, wenn vorher lange genug abgesenkt wurde.
//! * FET: Spitzenpegel und sehr kurze Zeiten. "Alle" steht fuer alle Ratio Tasten zugleich:
//!   fast ein Limiter ohne Knie, mit deutlich mehr Farbe.
//! * Bus: Effektivwert, sanftes Knie, die Rueckstellung passt sich dem Material an.
//! * Roehre: Das Verhaeltnis waechst mit dem Pegel ueber der Schwelle bis zum gewaehlten Wert.
//!
//! Die programmabhaengige Rueckstellung besteht aus zwei Speichern: Ein schneller folgt der
//! Kennlinie, ein traeger laedt sich langsam auf einen Teil davon auf. Es gilt die groessere
//! Absenkung. Beide Kanaele werden gleich abgesenkt, damit das Stereobild steht.
//!
//! Attack und Release laufen von 0 (schnell) bis 1 (langsam) im Bereich der Bauart. Die Farbe ist
//! eine weiche Kennlinie nach der Absenkung (`Colour`). Mix mischt den um dieselbe Latenz
//! verzoegerten Eingang dazu.

use super::amp::{SMOOTH_SECS, clean_input, db_to_lin, defaults, pick, store, valid_rate};
use super::preamp73::{Colour, GlidingShaper, dc_coef};
use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Smoothed, coef};
use std::f32::consts::SQRT_2;

/// Kleinster erkannter Pegel (-120 dB), schuetzt vor log10(0).
const MIN_LEVEL: f32 = 1e-6;
/// Faktor von dB auf den natuerlichen Logarithmus des Amplitudenfaktors.
const DB_TO_NEPER: f32 = std::f32::consts::LN_10 / 20.0;
/// Weg in dB, ueber den die Roehre ihr volles Verhaeltnis erreicht.
const GROW_DB: f32 = 12.0;

/// Eigenschaften einer Bauart, Zeiten in Sekunden.
#[derive(Clone, Copy)]
struct Model {
    attack: (f32, f32),
    release: (f32, f32),
    /// Fenster des Effektivwerts, sehr kurz heisst Spitzenpegel.
    window: f32,
    knee_db: f32,
    /// Ob das Verhaeltnis mit dem Pegel waechst.
    grows: bool,
    /// Anteil der Absenkung, den der traege Speicher haelt, seine Ladezeit und Rueckstellung.
    hold: f32,
    charge: f32,
    slow: f32,
    /// Staerke und Unsymmetrie der Farbe.
    colour: (f32, f32),
}

const PEAK: f32 = 1e-5;

const MODELS: [Model; 4] = [
    Model {
        attack: (0.005, 0.03),
        release: (0.04, 0.15),
        window: 0.005,
        knee_db: 14.0,
        grows: false,
        hold: 0.5,
        charge: 0.4,
        slow: 2.5,
        colour: (1.5, 0.5),
    },
    Model {
        attack: (0.000_02, 0.000_8),
        release: (0.05, 1.1),
        window: PEAK,
        knee_db: 3.0,
        grows: false,
        hold: 0.0,
        charge: 1.0,
        slow: 1.0,
        colour: (3.0, 0.2),
    },
    Model {
        attack: (0.000_1, 0.03),
        release: (0.08, 0.6),
        window: 0.008,
        knee_db: 8.0,
        grows: false,
        hold: 0.6,
        charge: 0.8,
        slow: 1.2,
        colour: (1.0, 0.1),
    },
    Model {
        attack: (0.000_4, 0.02),
        release: (0.2, 2.0),
        window: 0.002,
        knee_db: 0.0,
        grows: true,
        hold: 0.3,
        charge: 1.5,
        slow: 5.0,
        colour: (2.5, 0.8),
    },
];

/// Verhaeltnisse der Wahl. Das letzte steht fuer alle Tasten zugleich.
const RATIOS: [f32; 6] = [2.0, 4.0, 8.0, 12.0, 20.0, 100.0];
const ALL_BUTTONS: f32 = 5.0;
const FET: f32 = 1.0;
/// Faktor auf die Farbe, wenn beim FET alle Tasten gedrueckt sind.
const ALL_BUTTONS_COLOUR: f32 = 2.5;

pub const PARAMS: [Param; 8] = [
    Param::choice("Bauart", &["Opto", "FET", "Bus", "Röhre"], 2),
    Param::linear("Schwelle", (-48.0, 0.0), -20.0, Unit::Db),
    Param::choice("Ratio", &["2:1", "4:1", "8:1", "12:1", "20:1", "Alle"], 1),
    Param::percent("Attack", 0.4),
    Param::percent("Release", 0.3),
    Param::percent("Farbe", 0.3),
    Param::linear("Ausgleich", (-12.0, 24.0), 2.0, Unit::Db),
    Param::percent("Mix", 1.0),
];

/// Zeitwert zwischen `lo` und `hi`, logarithmisch verteilt.
fn between((lo, hi): (f32, f32), position: f32) -> f32 {
    lo * (hi / lo).powf(position)
}

/// Kompressor mit vier Bauarten, siehe Moduldoku.
pub struct VintageComp {
    sr: f32,
    values: [f32; PARAMS.len()],
    primed: bool,
    smooth_k: f32,
    dc_k: f32,
    attack_k: f32,
    release_k: f32,
    window_k: f32,
    /// Die Bauart hoert auf Spitzen statt auf den Effektivwert.
    peaks: bool,
    charge_k: f32,
    slow_k: f32,
    hold: f32,
    threshold: Smoothed,
    /// Anteil des Pegels ueber der Schwelle, der wegfaellt: 1 - 1 / Verhaeltnis.
    slope: Smoothed,
    knee: Smoothed,
    /// 0 festes, 1 wachsendes Verhaeltnis.
    grows: Smoothed,
    makeup: Smoothed,
    mix: Smoothed,
    mean_square: f32,
    /// Absenkung der beiden Speicher in dB, positiv.
    fast: f32,
    held: f32,
    shaper: GlidingShaper,
    colour: [Colour; 2],
    dry: [DryLine; 2],
}

/// Haelt den Eingang um die Latenz der Farbe zurueck.
struct DryLine {
    buf: Vec<f32>,
    pos: usize,
}

impl DryLine {
    fn new(delay: usize) -> Self {
        Self {
            buf: vec![0.0; delay.max(1)],
            pos: 0,
        }
    }

    fn tick(&mut self, x: f32) -> f32 {
        let old = std::mem::replace(&mut self.buf[self.pos], x);
        self.pos = if self.pos + 1 < self.buf.len() {
            self.pos + 1
        } else {
            0
        };
        old
    }
}

impl VintageComp {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let colour = [Colour::new(), Colour::new()];
        let latency = colour[0].latency();
        let mut fx = Self {
            sr,
            values: defaults(&PARAMS),
            primed: false,
            smooth_k: 1.0,
            dc_k: 0.0,
            attack_k: 1.0,
            release_k: 1.0,
            window_k: 1.0,
            peaks: false,
            charge_k: 1.0,
            slow_k: 1.0,
            hold: 0.0,
            threshold: Smoothed::new(0.0),
            slope: Smoothed::new(0.0),
            knee: Smoothed::new(0.0),
            grows: Smoothed::new(0.0),
            makeup: Smoothed::new(1.0),
            mix: Smoothed::new(1.0),
            mean_square: 0.0,
            fast: 0.0,
            held: 0.0,
            shaper: GlidingShaper::new(),
            colour,
            dry: [DryLine::new(latency), DryLine::new(latency)],
        };
        fx.update();
        fx
    }

    /// Aktuelle Absenkung in dB als positive Zahl, fuer die Anzeige.
    #[must_use]
    pub fn gain_reduction_db(&self) -> f32 {
        self.fast.max(self.held)
    }

    fn update(&mut self) {
        let [kind, threshold, ratio, attack, release, colour, makeup, mix] = self.values;
        let model = pick(&MODELS, kind);
        let sr = self.sr;
        let jump = !self.primed;
        self.smooth_k = coef(SMOOTH_SECS, sr);
        self.dc_k = dc_coef(sr);
        self.attack_k = coef(between(model.attack, attack), sr);
        self.release_k = coef(between(model.release, release), sr);
        self.window_k = coef(model.window, sr);
        self.peaks = model.window == PEAK;
        self.charge_k = coef(model.charge, sr);
        self.slow_k = coef(model.slow * (0.5 + release), sr);
        self.hold = model.hold;
        let all = kind == FET && ratio == ALL_BUTTONS;
        self.threshold.set(threshold, -80.0, 0.0, jump);
        self.slope
            .set(1.0 - 1.0 / pick(&RATIOS, ratio), 0.0, 1.0, jump);
        self.knee
            .set(if all { 0.0 } else { model.knee_db }, 0.0, 48.0, jump);
        self.grows
            .set(if model.grows { 1.0 } else { 0.0 }, 0.0, 1.0, jump);
        self.makeup.set(db_to_lin(makeup), 0.0, 100.0, jump);
        self.mix.set(mix, 0.0, 1.0, jump);
        let (strength, asymmetry) = model.colour;
        let strength = strength * if all { ALL_BUTTONS_COLOUR } else { 1.0 };
        self.shaper.set(strength * colour * 2.0, asymmetry, jump);
    }

    fn snap(&mut self) {
        for s in [
            &mut self.threshold,
            &mut self.slope,
            &mut self.knee,
            &mut self.grows,
            &mut self.makeup,
            &mut self.mix,
        ] {
            s.snap();
        }
        self.shaper.snap();
    }

    /// Kennlinie: Absenkung in dB fuer `over` dB ueber der Schwelle.
    fn curve(over: f32, slope: f32, knee: f32, grows: f32) -> f32 {
        let fixed = if 2.0 * over <= -knee {
            0.0
        } else if 2.0 * over < knee {
            (over + 0.5 * knee).powi(2) / (2.0 * knee)
        } else {
            over
        };
        let growing = if grows > 0.0 && over > 0.0 {
            over - GROW_DB * (1.0 - (-over / GROW_DB).exp())
        } else {
            0.0
        };
        slope * (fixed + grows * (growing - fixed))
    }

    /// Verstaerkung fuer das naechste Sample beim gemeinsamen Spitzenwert `peak`.
    fn gain(&mut self, peak: f32) -> f32 {
        let k = self.smooth_k;
        self.mean_square =
            flush_denormal(self.mean_square + self.window_k * (peak * peak - self.mean_square));
        // Ein Sinus zeigt auch als Effektivwert seinen Scheitelwert.
        let level = if self.peaks {
            peak
        } else {
            self.mean_square.max(0.0).sqrt() * SQRT_2
        };
        let over = 20.0 * level.max(MIN_LEVEL).log10() - self.threshold.next(k);
        let target = Self::curve(
            over,
            self.slope.next(k),
            self.knee.next(k),
            self.grows.next(k),
        );
        let fast_k = if target > self.fast {
            self.attack_k
        } else {
            self.release_k
        };
        self.fast = flush_denormal(self.fast + fast_k * (target - self.fast));
        let share = self.hold * self.fast;
        let held_k = if share > self.held {
            self.charge_k
        } else {
            self.slow_k
        };
        self.held = flush_denormal(self.held + held_k * (share - self.held));
        (-self.fast.max(self.held) * DB_TO_NEPER).exp()
    }
}

impl VintageComp {
    /// Ein Stereo Sample, der Detektor hoert auf `key`.
    fn tick(&mut self, input: [f32; 2], key: [f32; 2]) -> (f32, f32) {
        let gain = self.gain(key[0].abs().max(key[1].abs()));
        let makeup = self.makeup.next(self.smooth_k);
        let mix = self.mix.next(self.smooth_k);
        let shaper = self.shaper.next(self.smooth_k);
        let mut out = input;
        for ((x, colour), dry) in out.iter_mut().zip(&mut self.colour).zip(&mut self.dry) {
            let wet = colour.tick(*x * gain, shaper, self.dc_k) * makeup;
            let dry = dry.tick(*x);
            *x = sanitize(dry + mix * (wet - dry));
        }
        (out[0], out[1])
    }
}

impl Effect for VintageComp {
    fn reset(&mut self) {
        (self.mean_square, self.fast, self.held) = (0.0, 0.0, 0.0);
        self.colour.iter_mut().for_each(Colour::reset);
        self.dry.iter_mut().for_each(|d| d.buf.fill(0.0));
        self.primed = false;
        self.snap();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let Some(sr) = valid_rate(sr) else { return };
        self.sr = sr;
        self.reset();
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let input = [clean_input(*l), clean_input(*r)];
            (*l, *r) = self.tick(input, input);
        }
    }
}

impl RackEffect for VintageComp {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if store(&PARAMS, &mut self.values, index, value) {
            self.update();
        }
    }

    fn process_keyed(&mut self, left: &mut [f32], right: &mut [f32], key: (&[f32], &[f32])) {
        self.primed = true;
        let keys = key.0.iter().zip(key.1);
        for ((l, r), (kl, kr)) in left.iter_mut().zip(right.iter_mut()).zip(keys) {
            let input = [clean_input(*l), clean_input(*r)];
            (*l, *r) = self.tick(input, [clean_input(*kl), clean_input(*kr)]);
        }
    }

    fn latency_samples(&self) -> usize {
        self.colour[0].latency()
    }

    fn reduction_db(&self) -> Option<f32> {
        Some(self.gain_reduction_db())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{
        assert_no_clicks, default_level_change, harmonic_db, measured_latency, render, scaled,
    };
    use crate::rack::checks;
    use crate::testutil::{SR, noise, sine};

    const OPTO: f32 = 0.0;
    const BUS: f32 = 2.0;
    const TUBE: f32 = 3.0;

    /// Ohne Farbe und Ausgleich, Schwelle -30 dB.
    fn comp(kind: f32, settings: &[(usize, f32)]) -> VintageComp {
        let mut fx = VintageComp::new(SR);
        for (i, v) in [(0, kind), (1, -30.0), (5, 0.0), (6, 0.0)] {
            fx.set_param(i, v);
        }
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    #[test]
    fn the_key_steers_the_reduction() {
        let quiet = scaled(&sine(440.0, 24_000), 0.01);
        let loud = sine(100.0, 24_000);
        for kind in 0..MODELS.len() {
            let run = |key: &[f32]| {
                let mut fx = comp(kind as f32, &[]);
                let (mut l, mut r) = (quiet.clone(), quiet.clone());
                fx.process_keyed(&mut l, &mut r, (key, key));
                (fx.gain_reduction_db(), l)
            };
            assert!(run(&loud).0 > 6.0, "{kind}");
            assert_eq!(run(&vec![0.0; quiet.len()]).0, 0.0, "{kind}");
            // Der eigene Eingang als Schluessel klingt wie ohne.
            let mut fx = comp(kind as f32, &[]);
            let (mut l, mut r) = (quiet.clone(), quiet.clone());
            fx.process(&mut l, &mut r);
            assert_eq!(run(&quiet).1, l, "{kind}");
        }
    }

    #[test]
    fn every_model_reduces_the_same_at_every_rate() {
        for kind in 0..MODELS.len() {
            let reduction = |sr: f32| {
                let mut fx = VintageComp::new(sr);
                for (i, v) in [(0, kind as f32), (1, -30.0)] {
                    fx.set_param(i, v);
                }
                let mut l: Vec<f32> = (0..(0.4 * sr) as usize)
                    .map(|i| 0.316 * (std::f32::consts::TAU * 1_000.0 * i as f32 / sr).sin())
                    .collect();
                let mut r = l.clone();
                fx.process(&mut l, &mut r);
                fx.gain_reduction_db()
            };
            let want = reduction(48_000.0);
            for sr in [44_100.0, 96_000.0, 192_000.0] {
                let got = reduction(sr);
                assert!((got - want).abs() < 0.5, "{kind} {sr}: {got} statt {want}");
            }
        }
    }

    /// Spielt `secs` lang einen Sinus mit `db` Spitze und liefert die Absenkung am Ende.
    fn play(fx: &mut VintageComp, db: f32, secs: f32) -> f32 {
        let tone = scaled(&sine(1_000.0, (secs * SR) as usize), db_to_lin(db));
        render(fx, &tone);
        fx.gain_reduction_db()
    }

    /// Zeit in ms, bis die Absenkung in Stille auf `share` gefallen ist.
    fn release_ms(fx: &mut VintageComp, share: f32) -> f32 {
        let start = fx.gain_reduction_db();
        let mut ms = 0.0;
        while fx.gain_reduction_db() > start * share && ms < 4_000.0 {
            play(fx, -200.0, 0.002);
            ms += 2.0;
        }
        ms
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(VintageComp::new(sr)));
    }

    #[test]
    fn below_the_threshold_only_the_latency_remains() {
        for kind in 0..4 {
            let mut fx = comp(kind as f32, &[(1, 0.0)]);
            let input = scaled(&noise(2_000, 5), 0.05);
            let out = render(&mut fx, &input);
            for (a, b) in input.iter().zip(&out[fx.latency_samples()..]) {
                assert!((a - b).abs() < 1e-6);
            }
        }
        let mut fx = VintageComp::new(SR);
        assert_eq!((measured_latency(&mut fx), fx.latency_samples()), (8, 8));
    }

    #[test]
    fn mix_blends_the_delayed_input_without_comb_filtering() {
        let mut fx = comp(FET, &[(7, 0.0)]);
        let input = scaled(&noise(2_000, 5), 0.5);
        let out = render(&mut fx, &input);
        for (a, b) in input.iter().zip(&out[fx.latency_samples()..]) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn ratios_reduce_as_the_curve_says() {
        // 20 dB ueber der Schwelle, weit ausserhalb des Knies.
        for (choice, ratio) in RATIOS.into_iter().enumerate() {
            let mut fx = comp(BUS, &[(2, choice as f32)]);
            let got = play(&mut fx, -10.0, 0.25);
            let want = 20.0 * (1.0 - 1.0 / ratio);
            assert!((got - want).abs() < 0.7, "{ratio}: {got} {want}");
        }
    }

    #[test]
    fn fet_attacks_far_faster_than_opto() {
        // Anteil der Absenkung nach 1 ms gegen den eingeschwungenen Wert, beide ganz schnell.
        let share = |kind| {
            let mut fx = comp(kind, &[(3, 0.0)]);
            let early = play(&mut fx, -10.0, 0.001);
            early / play(&mut fx, -10.0, 0.2)
        };
        assert!(share(FET) > 0.8, "{}", share(FET));
        assert!(share(OPTO) < 0.2, "{}", share(OPTO));
    }

    #[test]
    fn opto_releases_in_two_stages_that_depend_on_the_program() {
        let after = |secs, share| {
            let mut fx = comp(OPTO, &[]);
            play(&mut fx, -10.0, secs);
            release_ms(&mut fx, share)
        };
        // Nach langer Absenkung geht der erste Teil schnell, der Rest dauert viel laenger.
        let (first, rest) = (after(1.5, 0.6), after(1.5, 0.2));
        assert!(first < 120.0, "{first}");
        assert!(rest > 10.0 * first, "{first} {rest}");
        // Nach einem kurzen Stoss ist der traege Speicher leer.
        assert!(after(0.03, 0.2) < 0.3 * rest);
    }

    #[test]
    fn bus_release_slows_down_for_dense_material() {
        let after = |secs| {
            let mut fx = comp(BUS, &[(3, 0.2), (4, 0.2)]);
            play(&mut fx, -10.0, secs);
            release_ms(&mut fx, 0.3)
        };
        assert!(
            after(2.0) > 2.0 * after(0.05),
            "{} {}",
            after(2.0),
            after(0.05)
        );
    }

    #[test]
    fn tube_ratio_grows_with_the_level() {
        let slope = |low: f32, high: f32| {
            let at = |db| play(&mut comp(TUBE, &[(2, 4.0)]), db, 0.3);
            (at(high) - at(low)) / (high - low)
        };
        let (gentle, steep) = (slope(-29.0, -26.0), slope(-9.0, -6.0));
        assert!(gentle < 0.3, "{gentle}");
        assert!(steep > 0.7, "{steep}");
    }

    #[test]
    fn colour_adds_harmonics_and_all_buttons_adds_more() {
        let third =
            |settings: &[(usize, f32)]| harmonic_db(&mut comp(FET, settings), 1_000.0, 0.25, 3);
        let clean = third(&[(1, 0.0), (5, 0.0)]);
        let dirty = third(&[(1, 0.0), (5, 1.0)]);
        assert!(clean < -90.0, "{clean}");
        assert!(dirty > -40.0, "{dirty}");
        assert!(third(&[(1, 0.0), (5, 1.0), (2, ALL_BUTTONS)]) > dirty + 3.0);
        // Die Roehre faerbt vorwiegend gerade.
        let tube = |n| harmonic_db(&mut comp(TUBE, &[(1, 0.0), (5, 1.0)]), 1_000.0, 0.25, n);
        assert!(tube(2) > tube(3));
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut VintageComp::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(VintageComp::new, 0.03);
    }
}
