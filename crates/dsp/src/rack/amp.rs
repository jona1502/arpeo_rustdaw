//! Verstaerker und Lautsprecher fuer Gitarre und Bass.
//!
//! Signalweg je Kanal: Hochpass und breite Mittenbetonung (vier Spielarten mit eigenen Werten),
//! zwei weiche, unsymmetrische Kennlinien in Reihe mit Koppelfilter dazwischen, Klangregelung
//! (Tiefen und Hoehen Kuhschwanz, Mitten Glocke, Praesenz) und eine Box aus Hochpass, drei
//! Glocken und einem Tiefpass 4. Ordnung. Die Box ist ein Filtermodell und keine Faltung.
//!
//! Die Kennlinien laufen mit vierfacher Abtastrate, damit ihre Obertoene sich nicht als schiefe
//! Toene ins Hoerbare spiegeln. Die Filter dafuer sind linearphasige Halbband Filter
//! (`Halfband`), die Latenz ist daher eine feste, ganze Zahl Samples ohne Phasendrehung. Der
//! Pegel wird so nachgefuehrt, dass ein Sinus mit -12 dB bei jedem Gain etwa gleich laut bleibt.
//!
//! Die Bausteine am Anfang (Halbband Filter, Kennlinie, Reglerspeicher) nutzen auch die anderen
//! Effekte mit Kennlinie.

use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind, StereoBiquad};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, Smoothed, coef, ramp_len};
use std::f32::consts::{FRAC_1_SQRT_2, TAU};

/// Groesster Eingang, haelt auch bei Muell im Signal alle Zwischenwerte endlich.
const INPUT_LIMIT: f32 = 1_000.0;
/// Zeitkonstante der Reglerglaettung in Sekunden.
pub(crate) const SMOOTH_SECS: f32 = 0.02;
/// Dauer einer Ueberblendung in Sekunden.
pub(crate) const FADE_SECS: f32 = 0.02;
/// Bezugspegel der Nachfuehrung, -12 dB.
pub(crate) const REFERENCE: f32 = 0.25;

/// `sr`, falls brauchbar.
pub(crate) fn valid_rate(sr: f32) -> Option<f32> {
    (sr.is_finite() && (8_000.0..=768_000.0).contains(&sr)).then_some(sr)
}

pub(crate) fn db_to_lin(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

/// Endlicher Eingang in sicheren Grenzen.
pub(crate) fn clean_input(x: f32) -> f32 {
    sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT)
}

/// Die Vorgaben einer Reglertabelle.
pub(crate) fn defaults<const N: usize>(params: &[Param; N]) -> [f32; N] {
    params.map(|p| p.default)
}

/// Uebernimmt einen Reglerwert. `true`, wenn sich etwas geaendert hat.
pub(crate) fn store(params: &[Param], values: &mut [f32], index: usize, value: f32) -> bool {
    let (Some(param), Some(slot)) = (params.get(index), values.get_mut(index)) else {
        return false;
    };
    match param.accept(value) {
        Some(value) if value != *slot => {
            *slot = value;
            true
        }
        _ => false,
    }
}

/// Eintrag einer Tabelle zum Wert einer Wahl.
pub(crate) fn pick<T: Copy, const N: usize>(table: &[T; N], value: f32) -> T {
    table[(value as usize).min(N - 1)]
}

/// Weiche, ungerade Kennlinie: Steigung 1 im Ursprung, laeuft bei 3 ohne Knick in 1 ein.
pub(crate) fn soft_clip(x: f32) -> f32 {
    let x = x.clamp(-3.0, 3.0);
    let x2 = x * x;
    x * (27.0 + x2) / (27.0 + 9.0 * x2)
}

/// Modifizierte Besselfunktion I0 als Reihe, fuer das Kaiser Fenster.
fn bessel_i0(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..32 {
        term *= (x / (2.0 * k as f64)).powi(2);
        sum += term;
    }
    sum
}

/// Ringspeicher, der die letzten `n` Werte als zusammenhaengendes Stueck liefert.
struct History {
    buf: Vec<f32>,
    pos: usize,
    n: usize,
}

impl History {
    fn new(n: usize) -> Self {
        Self {
            buf: vec![0.0; 2 * n],
            pos: 0,
            n,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
    }

    fn push(&mut self, x: f32) {
        // Ohne Division, das laeuft je Sample viele Male.
        self.pos = if self.pos + 1 < self.n {
            self.pos + 1
        } else {
            0
        };
        self.buf[self.pos] = x;
        self.buf[self.pos + self.n] = x;
    }

    /// Alle `n` Werte, der neueste zuletzt.
    fn window(&self) -> &[f32] {
        &self.buf[self.pos + 1..=self.pos + self.n]
    }

    /// Der Wert vor `ago` Samples, `ago` kleiner als `n`.
    fn ago(&self, ago: usize) -> f32 {
        self.buf[self.pos + self.n - ago]
    }
}

/// Skalarprodukt in Achtergruppen, damit der Compiler es vektorisieren kann.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for ((s, a), b) in acc.iter_mut().zip(a).zip(b) {
            *s += a * b;
        }
    }
    acc.iter().sum()
}

/// Verdoppelt die Abtastrate und halbiert sie wieder, linearphasig (Kaiser Fenster, etwa 70 dB).
///
/// Jede zweite Stuetzstelle eines Halbband Filters ist 0 und die mittlere 0,5. Es bleibt also je
/// Richtung ein kurzes Filter fuer die geraden Samples und eine Verzoegerung fuer die ungeraden.
pub(crate) struct Halfband {
    taps: Vec<f32>,
    up: History,
    even: History,
    odd: History,
}

impl Halfband {
    /// `n` Stuetzstellen, ein Vielfaches von 8. Hin und zurueck verzoegert um `n - 1` Samples.
    pub(crate) fn new(n: usize) -> Self {
        let n = n.next_multiple_of(8).max(8);
        let center = (n - 1) as f64;
        let mut taps: Vec<f64> = (0..n)
            .map(|k| {
                let d = 2.0 * k as f64 - center;
                let w = std::f64::consts::FRAC_PI_2 * d;
                let window = (1.0 - (d / (center + 1.0)).powi(2)).max(0.0).sqrt();
                w.sin() / w * bessel_i0(7.0 * window)
            })
            .collect();
        let sum: f64 = taps.iter().sum();
        taps.iter_mut().for_each(|t| *t /= sum);
        Self {
            taps: taps.into_iter().map(|t| t as f32).collect(),
            up: History::new(n),
            even: History::new(n),
            odd: History::new(n),
        }
    }

    pub(crate) fn latency(&self) -> usize {
        self.taps.len() - 1
    }

    pub(crate) fn reset(&mut self) {
        self.up.reset();
        self.even.reset();
        self.odd.reset();
    }

    /// Zwei Samples der doppelten Rate.
    pub(crate) fn up(&mut self, x: f32) -> [f32; 2] {
        self.up.push(x);
        let half = self.taps.len() / 2;
        [dot(&self.taps, self.up.window()), self.up.ago(half - 1)]
    }

    /// Zurueck auf ein Sample.
    pub(crate) fn down(&mut self, [even, odd]: [f32; 2]) -> f32 {
        let half = self.taps.len() / 2;
        self.even.push(even);
        // Das ungerade Sample dieses Paars zaehlt erst ab dem naechsten.
        let delayed = self.odd.ago(half - 1);
        self.odd.push(odd);
        0.5 * (dot(&self.taps, self.even.window()) + delayed)
    }

    /// Der Eingang von [`Halfband::up`], passend zum Ausgang von [`Halfband::down`] verzoegert.
    pub(crate) fn dry(&self) -> f32 {
        self.up.ago(self.taps.len() - 1)
    }
}

/// Eine Spielart: Filter vor und zwischen den Stufen, Bereich des Gains und Kennlinie.
#[derive(Clone, Copy)]
struct Voice {
    low_hz: f32,
    push_db: f32,
    /// Verstaerkung der ersten Stufe bei Gain 0 und 1 in dB.
    gain_db: (f32, f32),
    /// Verstaerkung der zweiten Stufe.
    second: f32,
    /// Arbeitspunkt, macht die Kennlinie unsymmetrisch.
    bias: f32,
    top_hz: f32,
}

const VOICES: [Voice; 4] = [
    Voice {
        low_hz: 60.0,
        push_db: 0.0,
        gain_db: (-6.0, 14.0),
        second: 0.6,
        bias: 0.12,
        top_hz: 14_000.0,
    },
    Voice {
        low_hz: 110.0,
        push_db: 3.0,
        gain_db: (6.0, 32.0),
        second: 1.8,
        bias: 0.3,
        top_hz: 9_000.0,
    },
    Voice {
        low_hz: 160.0,
        push_db: 6.0,
        gain_db: (20.0, 48.0),
        second: 3.5,
        bias: 0.35,
        top_hz: 7_000.0,
    },
    Voice {
        low_hz: 28.0,
        push_db: 1.5,
        gain_db: (-4.0, 24.0),
        second: 1.0,
        bias: 0.2,
        top_hz: 6_000.0,
    },
];

/// Eine Box: Hochpass, drei Glocken (Hz, dB, Guete) und Tiefpass.
#[derive(Clone, Copy)]
struct Cab {
    low_hz: f32,
    bells: [(f32, f32, f32); 3],
    top_hz: f32,
}

const CABS: [Cab; 3] = [
    Cab {
        low_hz: 90.0,
        bells: [(140.0, 3.0, 1.0), (450.0, -3.0, 0.8), (2_800.0, 4.0, 1.2)],
        top_hz: 5_200.0,
    },
    Cab {
        low_hz: 70.0,
        bells: [(110.0, 4.0, 1.0), (400.0, -4.0, 0.8), (2_400.0, 5.0, 1.2)],
        top_hz: 4_600.0,
    },
    Cab {
        low_hz: 38.0,
        bells: [(80.0, 3.0, 0.9), (500.0, -3.0, 0.7), (1_500.0, 2.0, 1.0)],
        top_hz: 3_500.0,
    },
];
/// Gueten eines Butterworth Tiefpasses 4. Ordnung.
const BUTTER4_Q: [f32; 2] = [0.541_2, 1.306_6];
/// Grenzfrequenz der Gleichanteil Sperre zwischen den Stufen in Hz.
const COUPLING_HZ: f32 = 25.0;

/// Werte der Kennlinien fuer beide Kanaele.
#[derive(Clone, Copy)]
struct Drive {
    gain: f32,
    second: f32,
    bias: f32,
    /// Ruhewerte der beiden Kennlinien, damit Stille Stille bleibt.
    rest: (f32, f32),
    level: f32,
    top_k: f32,
    coupling_k: f32,
}

impl Drive {
    fn first(&self, x: f32) -> f32 {
        soft_clip(x * self.gain + self.bias) - self.rest.0
    }

    fn last(&self, x: f32) -> f32 {
        soft_clip(x * self.second - 0.5 * self.bias) + self.rest.1
    }

    /// Fuehrt den Ausgang so nach, dass der Bezugspegel gleich laut herauskommt.
    fn match_level(&mut self) {
        self.rest = (soft_clip(self.bias), soft_clip(0.5 * self.bias));
        let peak = |x| self.last(self.first(x));
        let span = peak(REFERENCE) - peak(-REFERENCE);
        self.level = 2.0 * REFERENCE / span.max(1e-4);
    }
}

/// Die beiden Stufen eines Kanals mit vierfacher Abtastrate.
struct Stages {
    outer: Halfband,
    inner: Halfband,
    /// Macht die Latenz des inneren Filters zu einer ganzen Zahl Samples.
    pad: f32,
    low: f32,
    top: f32,
    low_out: f32,
}

impl Stages {
    fn new() -> Self {
        Self {
            outer: Halfband::new(32),
            inner: Halfband::new(16),
            pad: 0.0,
            low: 0.0,
            top: 0.0,
            low_out: 0.0,
        }
    }

    fn latency(&self) -> usize {
        self.outer.latency() + self.inner.latency().div_ceil(2)
    }

    fn reset(&mut self) {
        self.outer.reset();
        self.inner.reset();
        (self.pad, self.low, self.top, self.low_out) = (0.0, 0.0, 0.0, 0.0);
    }

    /// Ein Sample der vierfachen Rate.
    fn shape(&mut self, x: f32, d: &Drive) -> f32 {
        let first = d.first(x);
        self.low += d.coupling_k * (first - self.low);
        self.top += d.top_k * (first - self.low - self.top);
        d.last(self.top)
    }

    fn tick(&mut self, x: f32, d: &Drive) -> f32 {
        let wide = self.outer.up(x).map(|x| {
            let fine = self.inner.up(x);
            let a = self.shape(fine[0], d);
            let b = self.shape(fine[1], d);
            std::mem::replace(&mut self.pad, self.inner.down([a, b]))
        });
        let x = self.outer.down(wide);
        // Der Gleichanteil der zweiten Stufe faellt erst hier heraus, mit einfacher Abtastrate.
        self.low_out += 4.0 * d.coupling_k * (x - self.low_out);
        for state in [&mut self.low, &mut self.top, &mut self.low_out] {
            *state = flush_denormal(*state);
        }
        (x - self.low_out) * d.level
    }
}

/// Filter der Box eines Kanals.
struct CabFilters([Biquad; 6]);

impl CabFilters {
    fn new(sr: f32) -> Self {
        let flat = |kind| Biquad::new(sr, kind, 1_000.0, FRAC_1_SQRT_2, 0.0);
        Self([
            flat(FilterKind::HighPass),
            flat(FilterKind::Peak),
            flat(FilterKind::Peak),
            flat(FilterKind::Peak),
            flat(FilterKind::LowPass),
            flat(FilterKind::LowPass),
        ])
    }

    fn set(&mut self, cab: &Cab) {
        let [low, a, b, c, top_a, top_b] = &mut self.0;
        low.set_params(cab.low_hz, 0.8, 0.0);
        for (bell, (hz, db, q)) in [a, b, c].into_iter().zip(cab.bells) {
            bell.set_params(hz, q, db);
        }
        for (top, q) in [top_a, top_b].into_iter().zip(BUTTER4_Q) {
            top.set_params(cab.top_hz, q, 0.0);
        }
    }

    fn tick(&mut self, x: f32) -> f32 {
        self.0.iter_mut().fold(x, |x, f| f.process_sample(x))
    }
}

pub const PARAMS: [Param; 8] = [
    Param::choice("Kanal", &["Klar", "Crunch", "Lead", "Bass"], 1),
    Param::percent("Gain", 0.4),
    Param::linear("Bass", (-12.0, 12.0), 0.0, Unit::Db),
    Param::linear("Mitten", (-12.0, 12.0), 0.0, Unit::Db),
    Param::linear("Höhen", (-12.0, 12.0), 0.0, Unit::Db),
    Param::linear("Präsenz", (-12.0, 12.0), 0.0, Unit::Db),
    Param::choice("Box", &["Aus", "1x12", "4x12", "Bass"], 2),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
];

/// Gitarren und Bass Verstaerker mit Box, siehe Moduldoku.
pub struct Amp {
    sr: f32,
    values: [f32; PARAMS.len()],
    primed: bool,
    smooth_k: f32,
    gain: Smoothed,
    second: Smoothed,
    bias: Smoothed,
    top_k: Smoothed,
    output: Smoothed,
    /// Anteil der Box.
    cab_mix: Ramp,
    drive: Drive,
    /// Hochpass und Mittenbetonung vor den Stufen.
    input: [StereoBiquad; 2],
    /// Tiefen, Mitten, Hoehen, Praesenz.
    tone: [StereoBiquad; 4],
    stages: [Stages; 2],
    cabs: [CabFilters; 2],
}

impl Amp {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let flat = |kind, hz, q| StereoBiquad::new(sr, kind, hz, q, 0.0);
        let mut amp = Self {
            sr,
            values: defaults(&PARAMS),
            primed: false,
            smooth_k: 1.0,
            gain: Smoothed::new(1.0),
            second: Smoothed::new(1.0),
            bias: Smoothed::new(0.0),
            top_k: Smoothed::new(1.0),
            output: Smoothed::new(1.0),
            cab_mix: Ramp::new(1.0, ramp_len(FADE_SECS, sr)),
            drive: Drive {
                gain: 1.0,
                second: 1.0,
                bias: 0.0,
                rest: (0.0, 0.0),
                level: 1.0,
                top_k: 1.0,
                coupling_k: 0.0,
            },
            input: [
                flat(FilterKind::HighPass, 100.0, FRAC_1_SQRT_2),
                flat(FilterKind::Peak, 800.0, 0.5),
            ],
            tone: [
                flat(FilterKind::LowShelf, 120.0, FRAC_1_SQRT_2),
                flat(FilterKind::Peak, 550.0, 0.7),
                flat(FilterKind::HighShelf, 2_000.0, FRAC_1_SQRT_2),
                flat(FilterKind::Peak, 4_000.0, 0.8),
            ],
            stages: [Stages::new(), Stages::new()],
            cabs: [CabFilters::new(sr), CabFilters::new(sr)],
        };
        amp.update();
        amp
    }

    /// Rechnet die Ziele aller Regler neu.
    fn update(&mut self) {
        let [voice, gain, bass, mid, treble, presence, cab, output] = self.values;
        let voice = pick(&VOICES, voice);
        let (lo, hi) = voice.gain_db;
        let jump = !self.primed;
        self.smooth_k = coef(SMOOTH_SECS, self.sr);
        self.gain
            .set(db_to_lin(lo + gain * (hi - lo)), 0.0, 1e3, jump);
        self.second.set(voice.second, 0.0, 10.0, jump);
        self.bias.set(voice.bias, 0.0, 1.0, jump);
        let one_pole = |hz: f32| 1.0 - (-TAU * hz / (4.0 * self.sr)).exp();
        self.top_k.set(one_pole(voice.top_hz), 0.0, 1.0, jump);
        self.drive.coupling_k = one_pole(COUPLING_HZ);
        self.output.set(db_to_lin(output), 0.0, 10.0, jump);
        self.input[0].set_params(voice.low_hz, FRAC_1_SQRT_2, 0.0);
        self.input[1].set_params(800.0, 0.5, voice.push_db);
        self.tone[0].set_params(120.0, FRAC_1_SQRT_2, bass);
        self.tone[1].set_params(550.0, 0.7, mid);
        self.tone[2].set_params(2_000.0, FRAC_1_SQRT_2, treble);
        self.tone[3].set_params(4_000.0, 0.8, presence);
        if cab >= 1.0 {
            let cab = pick(&CABS, cab - 1.0);
            self.cabs.iter_mut().for_each(|c| c.set(&cab));
        }
        self.cab_mix.set_target(cab.min(1.0));
        if jump {
            self.snap();
        }
    }

    fn snap(&mut self) {
        for s in [
            &mut self.gain,
            &mut self.second,
            &mut self.bias,
            &mut self.top_k,
            &mut self.output,
        ] {
            s.snap();
        }
        self.cab_mix.snap();
        for f in self.input.iter_mut().chain(&mut self.tone) {
            f.snap();
        }
        for f in self.cabs.iter_mut().flat_map(|c| &mut c.0) {
            f.snap();
        }
        self.drive.gain = f32::NAN;
    }

    /// Schaltet die geglaetteten Werte der Kennlinien ein Sample weiter.
    fn advance(&mut self) {
        let k = self.smooth_k;
        let next = (self.gain.next(k), self.second.next(k), self.bias.next(k));
        self.drive.top_k = self.top_k.next(k);
        let d = &mut self.drive;
        if next != (d.gain, d.second, d.bias) {
            (d.gain, d.second, d.bias) = next;
            d.match_level();
        }
    }
}

impl Effect for Amp {
    fn reset(&mut self) {
        for f in self.input.iter_mut().chain(&mut self.tone) {
            f.reset();
        }
        for f in self.cabs.iter_mut().flat_map(|c| &mut c.0) {
            f.reset();
        }
        self.stages.iter_mut().for_each(Stages::reset);
        self.primed = false;
        self.snap();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let Some(sr) = valid_rate(sr) else { return };
        self.sr = sr;
        for f in self.input.iter_mut().chain(&mut self.tone) {
            f.set_sample_rate(sr);
        }
        for f in self.cabs.iter_mut().flat_map(|c| &mut c.0) {
            f.set_sample_rate(sr);
        }
        self.cab_mix = Ramp::new(self.cab_mix.target(), ramp_len(FADE_SECS, sr));
        self.reset();
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let n = left.len().min(right.len());
        let (left, right) = (&mut left[..n], &mut right[..n]);
        for x in left.iter_mut().chain(right.iter_mut()) {
            *x = clean_input(*x);
        }
        for f in &mut self.input {
            f.process(left, right);
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            self.advance();
            let [a, b] = &mut self.stages;
            *l = a.tick(*l, &self.drive);
            *r = b.tick(*r, &self.drive);
        }
        for f in &mut self.tone {
            f.process(left, right);
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mix = self.cab_mix.tick();
            let out = self.output.next(self.smooth_k);
            for (x, cab) in [l, r].into_iter().zip(&mut self.cabs) {
                *x = sanitize((*x + mix * (cab.tick(*x) - *x)) * out);
            }
        }
    }
}

impl RackEffect for Amp {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if store(&PARAMS, &mut self.values, index, value) {
            self.update();
        }
    }

    fn latency_samples(&self) -> usize {
        self.stages[0].latency()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    /// `x` mit `level` mal genommen.
    pub(crate) fn scaled(x: &[f32], level: f32) -> Vec<f32> {
        x.iter().map(|v| v * level).collect()
    }

    /// Schickt `input` auf beide Kanaele und liefert den linken.
    pub(crate) fn render(fx: &mut impl Effect, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        fx.process(&mut l, &mut r);
        l
    }

    /// Pegel des Tons `freq` in dB gegen den Grundton. Misst ueber die letzten 4800 Samples,
    /// Vielfache von 10 Hz liegen damit genau im Raster.
    pub(crate) fn tone_db(out: &[f32], freq: f32, fundamental: f32) -> f32 {
        let tail = &out[out.len() - 4_800..];
        to_db((power_at(tail, freq) / power_at(tail, fundamental)).sqrt())
    }

    /// Oberton Nummer `n` eines Sinus mit Spitze `level` in dB gegen den Grundton.
    pub(crate) fn harmonic_db(fx: &mut impl Effect, freq: f32, level: f32, n: u32) -> f32 {
        let out = render(fx, &scaled(&sine(freq, 9_600), level));
        tone_db(&out, freq * n as f32, freq)
    }

    /// Laenge der Verzoegerung mit der groessten Korrelation zwischen Ein und Ausgang.
    pub(crate) fn measured_latency(fx: &mut impl Effect) -> usize {
        let input = scaled(&noise(4_000, 3), 0.01);
        let out = render(fx, &input);
        let score = |lag: usize| -> f32 {
            input
                .iter()
                .zip(&out[lag..])
                .map(|(a, b)| a * b)
                .sum::<f32>()
        };
        (0..600)
            .max_by(|a, b| score(*a).total_cmp(&score(*b)))
            .unwrap()
    }

    /// Dreht jeden stetigen Regler im Klang von einer Grenze zur anderen und zurueck und prueft auf
    /// Spruenge.
    pub(crate) fn assert_no_clicks<T: RackEffect>(build: impl Fn(f32) -> T, limit: f32) {
        let params = build(SR).params();
        let input = scaled(&sine(200.0, 4_800), 0.25);
        for (i, p) in params.iter().enumerate() {
            let steady = |value| {
                let mut fx = build(SR);
                fx.set_param(i, value);
                max_step(&render(&mut fx, &input))
            };
            let bound = steady(p.min).max(steady(p.max));
            for (from, to) in [(p.min, p.max), (p.max, p.min)] {
                let mut fx = build(SR);
                fx.set_param(i, from);
                let out = run_with_change(&mut fx, &input, 2_400, |fx| fx.set_param(i, to));
                let step = max_step(&out);
                assert!(step < bound + limit, "{} auf {to}: {step}", p.name);
            }
        }
    }

    /// Unterschied der Lautheit in dB bei einem dichten Signal mit -18 dB Effektivwert.
    pub(crate) fn default_level_change(fx: &mut impl Effect) -> f32 {
        // Rosa gefaerbtes Rauschen, naeher an Musik als weisses.
        let mut low = 0.0;
        let pink: Vec<f32> = noise(24_000, 9)
            .iter()
            .map(|x| {
                low += 0.05 * (x - low);
                low + 0.1 * x
            })
            .collect();
        let input = scaled(&pink, 0.126 / rms(&pink));
        let out = render(fx, &input);
        to_db(rms(&out[4_800..]) / rms(&input[4_800..]))
    }

    fn amp(settings: &[(usize, f32)]) -> Amp {
        let mut amp = Amp::new(SR);
        for (i, v) in settings {
            amp.set_param(*i, *v);
        }
        amp
    }

    /// Klar, Gain 0, ohne Box.
    const CLEAN: [(usize, f32); 3] = [(0, 0.0), (1, 0.0), (6, 0.0)];

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Amp::new(sr)));
    }

    #[test]
    fn halfband_round_trip_is_a_pure_delay_in_the_audible_band() {
        let mut h = Halfband::new(32);
        for freq in [100.0, 5_000.0, 15_000.0, 19_000.0] {
            h.reset();
            let input = sine(freq, 2_000);
            for (i, x) in input.iter().enumerate() {
                let pair = h.up(*x);
                let y = h.down(pair);
                if i > 200 {
                    assert!((y - input[i - h.latency()]).abs() < 2e-3, "{freq}");
                    assert_eq!(h.dry(), input[i - h.latency()]);
                }
            }
        }
    }

    #[test]
    fn latency_matches_the_measured_delay_for_every_channel() {
        // Die Spitze der Korrelation verrutscht durch Tiefpass und Klangfilter um wenige Samples.
        for voice in 0..2 {
            let mut fx = amp(&CLEAN);
            fx.set_param(0, voice as f32);
            let measured = measured_latency(&mut fx);
            assert!(measured.abs_diff(fx.latency_samples()) <= 1, "{measured}");
        }
        assert_eq!(amp(&CLEAN).latency_samples(), 39);
    }

    #[test]
    fn gain_adds_harmonics_and_each_channel_drives_harder() {
        let third =
            |voice, gain| harmonic_db(&mut amp(&[(0, voice), (1, gain), (6, 0.0)]), 500.0, 0.25, 3);
        assert!(third(0.0, 0.0) < -40.0, "{}", third(0.0, 0.0));
        assert!(third(1.0, 0.9) > third(1.0, 0.1) + 6.0);
        assert!(third(0.0, 0.5) < third(1.0, 0.5) - 6.0);
        assert!(third(1.0, 0.5) < third(2.0, 0.5));
        assert!(third(2.0, 0.5) > -14.0);
        // Die unsymmetrische Kennlinie bringt auch gerade Obertoene.
        let second = harmonic_db(&mut amp(&[(6, 0.0)]), 500.0, 0.25, 2);
        assert!((-45.0..-6.0).contains(&second), "{second}");
    }

    #[test]
    fn oversampling_keeps_aliases_low() {
        // 5 kHz Lead: der 9. Oberton (45 kHz) laege ohne Oversampling bei 3 kHz, der 11. bei 7 kHz,
        // beide nur etwa 20 dB unter dem Grundton.
        let mut fx = amp(&[(0, 2.0), (1, 0.6), (6, 0.0)]);
        let out = render(&mut fx, &scaled(&sine(5_000.0, 14_400), 0.25));
        for alias in [3_000.0, 7_000.0] {
            let db = tone_db(&out, alias, 5_000.0);
            assert!(db < -42.0, "{alias}: {db}");
        }
    }

    #[test]
    fn tone_controls_move_their_range() {
        let quiet = |settings: &[(usize, f32)], freq| {
            let mut fx = amp(&CLEAN);
            settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
            let out = render(&mut fx, &scaled(&sine(freq, 4_800), 0.05));
            to_db(rms(&out[2_400..]))
        };
        for (index, freq, other) in [
            (2, 70.0, 5_000.0),
            (3, 550.0, 12_000.0),
            (4, 8_000.0, 100.0),
            (5, 4_000.0, 100.0),
        ] {
            let change = |f| quiet(&[(index, 12.0)], f) - quiet(&[], f);
            assert!(change(freq) > 8.0, "{index}: {}", change(freq));
            assert!(change(other).abs() < 1.5, "{index}: {}", change(other));
        }
    }

    #[test]
    fn cabinet_removes_fizz_and_rumble() {
        let at = |cab, freq| {
            let out = render(
                &mut amp(&[CLEAN[0], CLEAN[1], (6, cab)]),
                &sine(freq, 4_800),
            );
            to_db(rms(&out[2_880..]))
        };
        let [rumble, mid, fizz] = [25.0, 700.0, 10_000.0].map(|f| at(0.0, f));
        for cab in [1.0, 2.0, 3.0] {
            assert!(at(cab, 10_000.0) < fizz - 20.0);
            assert!(at(cab, 25.0) < rumble - 5.0);
            assert!((at(cab, 700.0) - mid).abs() < 4.0);
        }
        assert!(at(3.0, 50.0) > at(1.0, 50.0) + 4.0);
    }

    #[test]
    fn loudness_stays_put_over_gain_and_by_default() {
        for (voice, gain) in [
            (0, 0.0),
            (0, 1.0),
            (1, 0.0),
            (1, 1.0),
            (2, 0.0),
            (2, 1.0),
            (3, 1.0),
        ] {
            let mut fx = amp(&[(0, voice as f32), (1, gain), (6, 0.0)]);
            let db =
                to_db(rms(&render(&mut fx, &scaled(&sine(600.0, 4_800), 0.25))[2_400..]) / 0.1768);
            assert!(db.abs() < 4.5, "{voice} {gain}: {db}");
        }
        let change = default_level_change(&mut Amp::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(Amp::new, 0.02);
    }
}
