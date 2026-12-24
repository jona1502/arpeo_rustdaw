//! Klang einer Bandmaschine.
//!
//! Signalweg: Vorverzerrung (Hoehen anheben), magnetische Kennlinie mit zweifacher Abtastrate,
//! Entzerrung (genaues Gegenstueck), Tiefenhoecker und Hoehenabfall je nach Bandtempo, Gleichlauf,
//! Ausgang. Durch die Vorverzerrung saettigen Hoehen frueher, bei langsamem Band staerker.
//!
//! Die Hysterese ist eine Naeherung aus Spielelementen: Jedes folgt dem Signal erst, wenn es sich
//! um mehr als seinen Radius bewegt. Drei davon mit verschiedenem Radius, gemischt mit dem Signal
//! selbst und gefolgt von einer weichen Saettigung, ergeben eine Schleife mit Restmagnetisierung,
//! die nie instabil wird. Mehr Vormagnetisierung macht die Schleife schmaler, also sauberer, und
//! die Hoehen etwas dunkler, wenig macht leise Stellen rau.
//!
//! Der Eingang bestimmt nur die Aussteuerung, der Pegel wird nachgefuehrt. Der Gleichlauf bewegt
//! die Lesestelle einer Verzoegerung um eine Mitte. Bis zu den Vorgaben von Wow und Flutter liegt
//! die Mitte fest und zaehlt zur Latenz, um die auch das Trockensignal verzoegert ist. Staerkeres
//! Eiern braucht mehr Weg, dann rueckt die Mitte nach hinten: bei vollem Regler liegt das Band im
//! Mittel 1 ms hinter der gemeldeten Latenz. So kostet die seltene Stellung nicht immer Zeit.

use super::amp::{
    REFERENCE, SMOOTH_SECS, clean_input, db_to_lin, defaults, pick, soft_clip, store, valid_rate,
};
use super::oversample::First;
use super::preamp73::dc_coef;
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::{Effect, prefaulted_line};
use crate::lfo::Lfo;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Smoothed, clamp_finite, coef};

/// Eigenschaften eines Bandtempos.
#[derive(Clone, Copy)]
struct Speed {
    bump_hz: f32,
    bump_db: f32,
    top_hz: f32,
    /// Anhebung der Hoehen vor der Kennlinie.
    emphasis_db: f32,
}

const SPEEDS: [Speed; 3] = [
    Speed {
        bump_hz: 45.0,
        bump_db: 3.0,
        top_hz: 11_000.0,
        emphasis_db: 9.0,
    },
    Speed {
        bump_hz: 75.0,
        bump_db: 2.0,
        top_hz: 17_000.0,
        emphasis_db: 6.0,
    },
    Speed {
        bump_hz: 130.0,
        bump_db: 1.2,
        top_hz: 25_000.0,
        emphasis_db: 3.0,
    },
];
const EMPHASIS_HZ: f32 = 3_500.0;
const EMPHASIS_Q: f32 = 0.5;
const BUMP_Q: f32 = 0.9;
const TOP_Q: f32 = 0.6;
/// Aussteuerung bei Eingang 0 dB.
const BASE_DRIVE: f32 = 0.6;
/// Radien der Spielelemente im ausgesteuerten Signal.
const RADII: [f32; 3] = [0.01, 0.04, 0.12];
/// Groesster Anteil der Spielelemente, ohne Vormagnetisierung.
const MAX_LOOP: f32 = 0.6;
/// Wow aus zwei, Flutter aus zwei Schwingungen: Hz und Auslenkung in Sekunden bei vollem Regler.
const WOW: [(f32, f32); 2] = [(0.6, 0.000_7), (0.97, 0.000_3)];
const FLUTTER: [(f32, f32); 2] = [(6.3, 0.000_04), (11.7, 0.000_02)];
/// Kleinste Verzoegerung und Rand am anderen Ende, die Interpolation braucht beides.
const NEAREST: f32 = 1.0;
const MARGIN: usize = 4;
/// Der Gleichlauf aendert sich traege, sonst eiert das Drehen am Regler selbst.
const WOBBLE_SMOOTH_SECS: f32 = 0.2;

pub const PARAMS: [Param; 7] = [
    Param::linear("Eingang", (-12.0, 18.0), 0.0, Unit::Db),
    Param::choice("Tempo", &["7,5 ips", "15 ips", "30 ips"], 1),
    Param::percent("Vormagn.", 0.6),
    Param::percent("Wow", 0.1),
    Param::percent("Flutter", 0.15),
    Param::linear("Ausgang", (-24.0, 12.0), 0.0, Unit::Db),
    Param::percent("Mix", 1.0),
];

/// Groesste Auslenkung in Sekunden bei den Reglerstellungen `wow` und `flutter`.
fn reach([wow, flutter]: [f32; 2]) -> f32 {
    let sum = |table: [(f32, f32); 2]| table[0].1 + table[1].1;
    wow * sum(WOW) + flutter * sum(FLUTTER)
}

/// Werte der magnetischen Kennlinie fuer beide Kanaele.
#[derive(Clone, Copy)]
struct Magnet {
    drive: f32,
    /// Anteil der Spielelemente.
    share: f32,
    level: f32,
}

impl Magnet {
    /// Fuehrt den Ausgang nach, bei -12 dB bleibt der Pegel gleich.
    fn new(drive: f32, share: f32) -> Self {
        let peak = drive * REFERENCE;
        let played = RADII.iter().map(|r| (peak - r).max(0.0)).sum::<f32>() / RADII.len() as f32;
        let out = soft_clip(peak + share * (played - peak));
        Self {
            drive,
            share,
            level: REFERENCE / out.max(1e-4),
        }
    }
}

/// Ringspeicher mit zwei Leseweisen.
struct Line {
    buf: Vec<f32>,
    pos: usize,
}

impl Line {
    fn new(len: usize) -> Self {
        Self {
            buf: prefaulted_line(len),
            pos: 0,
        }
    }

    fn push(&mut self, x: f32) {
        self.pos = if self.pos + 1 < self.buf.len() {
            self.pos + 1
        } else {
            0
        };
        self.buf[self.pos] = x;
    }

    /// Wert vor `ago` Samples, hoechstens Laenge - 1.
    fn ago(&self, ago: usize) -> f32 {
        let len = self.buf.len();
        let ago = ago.min(len - 1);
        let index = if ago <= self.pos {
            self.pos - ago
        } else {
            self.pos + len - ago
        };
        self.buf[index]
    }

    /// Kubisch interpoliert (Hermite), bei ganzen Zahlen genau. `delay` mindestens 1.
    fn read(&self, delay: f32) -> f32 {
        let whole = delay as usize;
        let t = delay - whole as f32;
        let [a, b, c, d] = [
            self.ago(whole.saturating_sub(1)),
            self.ago(whole),
            self.ago(whole + 1),
            self.ago(whole + 2),
        ];
        let slope = 0.5 * (c - a);
        let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
        let c3 = 0.5 * (d - a) + 1.5 * (b - c);
        ((c3 * t + c2) * t + slope) * t + b
    }
}

/// Zustand eines Kanals.
struct Channel {
    /// Vorverzerrung, Entzerrung, Tiefenhoecker, Hoehenabfall.
    filters: [Biquad; 4],
    os: First,
    plays: [f32; 3],
    dc: f32,
    wet: Line,
    dry: Line,
}

impl Channel {
    /// `center` ist die feste Mitte, `room` die laengste Verzoegerung des Gleichlaufs.
    fn new(sr: f32, center: usize, room: usize) -> Self {
        let shelf = || Biquad::new(sr, FilterKind::HighShelf, EMPHASIS_HZ, EMPHASIS_Q, 0.0);
        let os = First::first();
        let latency = os.latency() + center;
        Self {
            filters: [
                shelf(),
                shelf(),
                Biquad::new(sr, FilterKind::Peak, 75.0, BUMP_Q, 0.0),
                Biquad::new(sr, FilterKind::LowPass, 17_000.0, TOP_Q, 0.0),
            ],
            os,
            plays: [0.0; 3],
            dc: 0.0,
            wet: Line::new(room + MARGIN),
            dry: Line::new(latency + 1),
        }
    }

    fn set(&mut self, speed: &Speed, top: f32) {
        let [pre, post, bump, low_pass] = &mut self.filters;
        pre.set_params(EMPHASIS_HZ, EMPHASIS_Q, speed.emphasis_db);
        post.set_params(EMPHASIS_HZ, EMPHASIS_Q, -speed.emphasis_db);
        bump.set_params(speed.bump_hz, BUMP_Q, speed.bump_db);
        low_pass.set_params(speed.top_hz * top, TOP_Q, 0.0);
    }

    fn reset(&mut self) {
        self.filters.iter_mut().for_each(Biquad::reset);
        self.os.reset();
        self.plays = [0.0; 3];
        self.dc = 0.0;
        self.wet.buf.fill(0.0);
        self.dry.buf.fill(0.0);
    }

    fn magnetise(&mut self, x: f32, m: &Magnet) -> f32 {
        let x = x * m.drive;
        for (play, r) in self.plays.iter_mut().zip(RADII) {
            *play = play.clamp(x - r, x + r);
        }
        let played = self.plays.iter().sum::<f32>() / RADII.len() as f32;
        soft_clip(x + m.share * (played - x)) * m.level
    }

    /// Bandklang bis vor den Gleichlauf, `delay` ist dessen Lesestelle.
    fn tick(&mut self, x: f32, m: &Magnet, dc_k: f32, delay: f32) -> f32 {
        self.dry.push(x);
        let x = self.filters[0].process_sample(x);
        let [a, b] = self.os.up(x);
        let pair = [self.magnetise(a, m), self.magnetise(b, m)];
        let x = self.os.down(pair);
        // Die Restmagnetisierung ist Gleichanteil.
        self.dc = flush_denormal(self.dc + dc_k * (x - self.dc));
        let [_, rest @ ..] = &mut self.filters;
        let x = rest
            .iter_mut()
            .fold(x - self.dc, |x, f| f.process_sample(x));
        self.wet.push(x);
        self.wet.read(delay)
    }
}

/// Bandmaschine, siehe Moduldoku.
pub struct Tape {
    sr: f32,
    /// Kleinste Mitte der Gleichlauf Verzoegerung und laengste Verzoegerung in Samples, beide
    /// fest nach dem Bau.
    center: usize,
    room: usize,
    values: [f32; PARAMS.len()],
    primed: bool,
    smooth_k: f32,
    wobble_k: f32,
    dc_k: f32,
    drive: Smoothed,
    share: Smoothed,
    magnet: Magnet,
    /// Wow und Flutter, je zwei Schwingungen.
    lfos: [[Lfo; 2]; 2],
    wobble: [Smoothed; 2],
    output: Smoothed,
    mix: Smoothed,
    channels: [Channel; 2],
}

/// Die Schwingungen des Gleichlaufs, alle beginnen bei 0.
fn lfos(sr: f32) -> [[Lfo; 2]; 2] {
    [WOW, FLUTTER].map(|pair| {
        pair.map(|(hz, _)| {
            let mut lfo = Lfo::new(sr);
            lfo.set_rate_hz(hz);
            lfo
        })
    })
}

impl Tape {
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let factory = [PARAMS[3].default, PARAMS[4].default];
        let center = (NEAREST + reach(factory) * sr).ceil() as usize;
        let room = (NEAREST + 2.0 * reach([1.0; 2]) * sr).ceil() as usize;
        let mut fx = Self {
            sr,
            center,
            room,
            values: defaults(&PARAMS),
            primed: false,
            smooth_k: 1.0,
            wobble_k: 1.0,
            dc_k: 0.0,
            drive: Smoothed::new(BASE_DRIVE),
            share: Smoothed::new(0.0),
            magnet: Magnet::new(BASE_DRIVE, 0.0),
            lfos: lfos(sr),
            wobble: [Smoothed::new(0.0), Smoothed::new(0.0)],
            output: Smoothed::new(1.0),
            mix: Smoothed::new(1.0),
            channels: [0, 1].map(|_| Channel::new(sr, center, room)),
        };
        fx.update();
        fx
    }

    fn update(&mut self) {
        let [input, speed, bias, wow, flutter, output, mix] = self.values;
        let jump = !self.primed;
        self.smooth_k = coef(SMOOTH_SECS, self.sr);
        self.wobble_k = coef(WOBBLE_SMOOTH_SECS, self.sr);
        self.dc_k = dc_coef(self.sr);
        self.drive
            .set(BASE_DRIVE * db_to_lin(input), 0.0, 100.0, jump);
        self.share.set(MAX_LOOP * (1.0 - bias), 0.0, 1.0, jump);
        for (slot, value) in self.wobble.iter_mut().zip([wow, flutter]) {
            slot.set(value, 0.0, 1.0, jump);
        }
        self.output.set(db_to_lin(output), 0.0, 10.0, jump);
        self.mix.set(mix, 0.0, 1.0, jump);
        let speed = pick(&SPEEDS, speed);
        for c in &mut self.channels {
            c.set(&speed, 1.3 - 0.5 * bias);
        }
        if jump {
            self.snap();
        }
    }

    fn snap(&mut self) {
        for s in [
            &mut self.drive,
            &mut self.share,
            &mut self.output,
            &mut self.mix,
        ]
        .into_iter()
        .chain(&mut self.wobble)
        {
            s.snap();
        }
        for f in self.channels.iter_mut().flat_map(|c| &mut c.filters) {
            f.snap();
        }
    }

    /// Lesestelle des Gleichlaufs fuer das naechste Sample.
    fn delay(&mut self) -> f32 {
        let mut secs = 0.0;
        let amounts = {
            let k = self.wobble_k;
            self.wobble.each_mut().map(|amount| amount.next(k))
        };
        for ((pair, table), amount) in self.lfos.iter_mut().zip([WOW, FLUTTER]).zip(amounts) {
            for (lfo, (_, depth)) in pair.iter_mut().zip(table) {
                secs += amount * depth * lfo.next_sample();
            }
        }
        let center = (NEAREST + reach(amounts) * self.sr).max(self.center as f32);
        // Bei einer hoeheren Abtastrate als beim Bau begrenzt der Platz den Weg.
        clamp_finite(center, center + secs * self.sr, NEAREST, self.room as f32)
    }
}

impl Effect for Tape {
    fn reset(&mut self) {
        self.lfos = lfos(self.sr);
        self.channels.iter_mut().for_each(Channel::reset);
        self.primed = false;
        self.snap();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        let Some(sr) = valid_rate(sr) else { return };
        self.sr = sr;
        for f in self.channels.iter_mut().flat_map(|c| &mut c.filters) {
            f.set_sample_rate(sr);
        }
        self.reset();
        self.update();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let latency = self.latency_samples();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let k = self.smooth_k;
            let next = (self.drive.next(k), self.share.next(k));
            if next != (self.magnet.drive, self.magnet.share) {
                self.magnet = Magnet::new(next.0, next.1);
            }
            let delay = self.delay();
            let out = self.output.next(k);
            let mix = self.mix.next(k);
            for (x, channel) in [l, r].into_iter().zip(&mut self.channels) {
                let wet = channel.tick(clean_input(*x), &self.magnet, self.dc_k, delay) * out;
                let dry = channel.dry.ago(latency);
                *x = sanitize(dry + mix * (wet - dry));
            }
        }
    }
}

impl RackEffect for Tape {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if store(&PARAMS, &mut self.values, index, value) {
            self.update();
        }
    }

    fn latency_samples(&self) -> usize {
        self.channels[0].os.latency() + self.center
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{
        assert_no_clicks, default_level_change, harmonic_db, measured_latency, render, scaled,
    };
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, sine, to_db};

    /// Ohne Gleichlauf Schwankung, dazu die genannten Regler.
    fn steady(settings: &[(usize, f32)]) -> Tape {
        let mut fx = Tape::new(SR);
        fx.set_param(3, 0.0);
        fx.set_param(4, 0.0);
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    /// Verstaerkung in dB bei `freq` fuer einen Sinus mit -12 dB.
    fn gain_at(settings: &[(usize, f32)], freq: f32) -> f32 {
        let input = scaled(&sine(freq, 9_600), 0.25);
        let out = render(&mut steady(settings), &input);
        to_db(rms(&out[4_800..]) / rms(&input[4_800..]))
    }

    /// Groesste Abweichung der Tonhoehe in Cent, aus den Abstaenden der Nulldurchgaenge.
    fn pitch_swing_cents(wow: f32, flutter: f32) -> f32 {
        let mut fx = steady(&[(3, wow), (4, flutter)]);
        let out = render(&mut fx, &scaled(&sine(3_000.0, 40_000), 0.25));
        let crossings: Vec<f32> = out
            .windows(2)
            .enumerate()
            .skip(2_000)
            .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
            .map(|(i, w)| i as f32 - 2_000.0 + w[0] / (w[0] - w[1]))
            .collect();
        // Am Anfang bewegen sich alle Schwingungen am schnellsten. Ueber 50 Perioden gemittelt, sonst zaehlt das Rauschen der Interpolation.
        crossings
            .windows(51)
            .map(|w| (1_200.0 * ((w[50] - w[0]) / 800.0).log2()).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Tape::new(sr)));
    }

    #[test]
    fn latency_is_measured_and_fixed_and_dry_is_untouched() {
        let mut fx = steady(&[(1, 2.0)]);
        let lag = fx.latency_samples();
        assert_eq!(lag, 8 + 7);
        assert!(measured_latency(&mut fx).abs_diff(lag) <= 1);
        let mut dry = steady(&[(6, 0.0)]);
        let input = scaled(&noise(2_000, 5), 0.5);
        let out = render(&mut dry, &input);
        for (a, b) in input.iter().zip(&out[lag..]) {
            assert!((a - b).abs() < 1e-6);
        }
        dry.set_sample_rate(96_000.0);
        assert_eq!(dry.latency_samples(), lag);
    }

    #[test]
    fn speeds_differ_in_head_bump_and_top_end() {
        let at = |speed, f| gain_at(&[(1, speed)], f) - gain_at(&[(1, speed)], 1_000.0);
        for (speed, s) in SPEEDS.iter().enumerate() {
            let bump = at(speed as f32, s.bump_hz);
            assert!((bump - s.bump_db).abs() < 0.8, "{speed}: {bump}");
        }
        assert!(at(0.0, 14_000.0) < at(1.0, 14_000.0) - 2.0);
        assert!(at(1.0, 14_000.0) < at(2.0, 14_000.0) - 0.5);
        assert!(at(2.0, 10_000.0) > -2.0, "{}", at(2.0, 10_000.0));
    }

    #[test]
    fn input_drives_the_tape_and_highs_saturate_first() {
        let third = |db, f| harmonic_db(&mut steady(&[(0, db)]), f, 0.25, 3);
        assert!(third(18.0, 500.0) > third(0.0, 500.0) + 10.0);
        assert!(third(18.0, 500.0) > -30.0, "{}", third(18.0, 500.0));
        // Ein lauter hoher Ton wird staerker gestaucht als ein tiefer.
        let squash = |f| {
            let level = |x: f32| {
                let out = render(&mut steady(&[(0, 9.0)]), &scaled(&sine(f, 9_600), x));
                to_db(rms(&out[4_800..]))
            };
            level(0.05) + 20.0 - level(0.5)
        };
        assert!(squash(6_000.0) > squash(300.0) + 1.0);
    }

    #[test]
    fn less_bias_widens_the_loop_and_distorts_quiet_signals() {
        let third = |bias| harmonic_db(&mut steady(&[(2, bias)]), 500.0, 0.05, 3);
        assert!(
            third(0.0) > third(1.0) + 15.0,
            "{} {}",
            third(0.0),
            third(1.0)
        );
    }

    #[test]
    fn the_curve_shows_hysteresis() {
        // Auf dem Weg nach oben liegt der Ausgang tiefer als auf dem Weg nach unten.
        let mut c = Channel::new(SR, 7, 110);
        let m = Magnet::new(1.0, MAX_LOOP);
        let loop_: Vec<f32> = sine(100.0, 960)
            .iter()
            .map(|x| c.magnetise(*x, &m))
            .collect();
        let (up, down) = (loop_[480], loop_[720]);
        assert!(down - up > 0.02, "{up} {down}");
    }

    #[test]
    fn wow_and_flutter_bend_the_pitch_a_little() {
        assert!(pitch_swing_cents(0.0, 0.0) < 0.2);
        let (wow, flutter) = (pitch_swing_cents(1.0, 0.0), pitch_swing_cents(0.0, 1.0));
        assert!((3.0..12.0).contains(&wow), "{wow}");
        assert!((2.0..8.0).contains(&flutter), "{flutter}");
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut Tape::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(Tape::new, 0.02);
    }
}
