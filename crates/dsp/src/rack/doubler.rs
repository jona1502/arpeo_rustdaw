//! Zwei bis vier Zusatzstimmen mit Verstimmung, Verzoegerung und langsamer Bewegung.
//!
//! Jede Stimme liest eine gemeinsame Leitung mit eigener Verzoegerung. Aendert sich diese
//! gleichmaessig, ist die Stimme verstimmt. Erreicht sie das Ende ihres Bereichs von 16 ms,
//! springt sie um eine Periode zurueck: die Sprungweite sucht ein Vergleich des Signals mit sich
//! selbst, ueberblendet wird 12 ms lang. So bleibt die Verstimmung dauerhaft gleich und ein Ton
//! schwebt an der Naht nicht. Eine langsame Schwankung je Stimme kommt obendrauf.
//!
//! Die Stimmen entstehen aus der Mitte des Signals. Das Direktsignal laeuft ohne Latenz durch.
//!
//! Alle Puffer entstehen im Konstruktor, `process` allokiert, sperrt und paniert nicht.

use super::tuner::track::{Decimator, Line, Sinc, TAPS, vertex};
use super::{Param, RackEffect, Unit};
use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, coef};
use std::f32::consts::{LN_2, TAU};

/// Regler des Effekts.
pub const PARAMS: [Param; 8] = [
    Param::choice("Stimmen", &["2", "3", "4"], 0),
    Param::linear("Verstimmung", (0.0, 50.0), 12.0, Unit::None),
    Param::linear("Verzögerung", (2.0, 60.0), 15.0, Unit::Ms),
    Param::percent("Bewegung", 0.3),
    Param::log("Tempo", (0.05, 3.0), 0.4, Unit::Hz),
    Param::percent("Breite", 1.0),
    Param::linear("Pegel", (-40.0, 6.0), -6.0, Unit::Db),
    Param::percent("Direkt", 1.0),
];

const VOICES: usize = 4;
/// Verstimmung je Stimme als Anteil des Reglers.
const DETUNE: [f32; VOICES] = [-1.0, 1.0, -0.6, 0.7];
/// Verzoegerung je Stimme als Anteil des Reglers.
const SPREAD: [f32; VOICES] = [1.0, 1.27, 1.61, 1.43];
/// Platz im Bild je Stimme als Anteil der Breite, die dritte sitzt bei drei Stimmen in der Mitte.
const PAN: [f32; VOICES] = [-1.0, 1.0, -0.4, 0.4];
/// Tempo der Bewegung je Stimme, ohne gemeinsamen Takt.
const PACE: [f32; VOICES] = [1.0, 0.83, 1.19, 0.71];
/// Bereich, in dem die Verzoegerung einer verstimmten Stimme wandert.
const RANGE_MS: f32 = 16.0;
/// Kleinster Sprung.
const MIN_JUMP_MS: f32 = 4.0;
/// Groesster Ausschlag der Bewegung.
const MOVE_MS: f32 = 1.5;
const FADE_MS: f32 = 12.0;
/// Laenge des Vergleichs bei der Suche der Sprungweite.
const MATCH_MS: f32 = 10.0;
const MAX_DELAY_MS: f32 = 60.0 * SPREAD[2] + RANGE_MS + 2.0 * MOVE_MS;
/// Samples zwischen zwei Suchen, damit nie zwei in einen Block fallen.
const SEARCH_GAP: u32 = 512;
const ROOM_SR: f32 = 192_000.0;
const MIN_SR: f32 = 8_000.0;
const MAX_INPUT: f32 = 1.0e4;

#[derive(Clone, Copy)]
struct Voice {
    /// Wandernder Teil der Verzoegerung in Samples.
    drift: f32,
    /// Verlassene Stelle waehrend der Ueberblendung und ihr Rest von 1 bis 0.
    old: f32,
    fade: f32,
    phase: f32,
    /// 1, wenn die Stimme zaehlt, gleitet beim Umschalten.
    level: f32,
    /// Platz im Bild von -1 bis 1, gleitet beim Umschalten.
    place: f32,
}

/// Zusatzstimmen neben dem Direktsignal.
pub struct Doubler {
    sr: f32,
    max_sr: f32,
    values: [f32; PARAMS.len()],
    primed: bool,
    detune: Smoothed,
    delay: Smoothed,
    depth: Smoothed,
    width: Smoothed,
    gain: Smoothed,
    direct: Smoothed,
    smooth: f32,
    slow: f32,
    line: Line,
    sinc: Sinc,
    dec: Decimator,
    low: Line,
    low_count: u64,
    now: u64,
    voices: [Voice; VOICES],
    search_wait: u32,
}

impl Doubler {
    /// Baut den Effekt, hier wird allokiert (nicht im Audio Thread).
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, 768_000.0)
        } else {
            48_000.0
        };
        let max_sr = sr.max(ROOM_SR);
        let room = (max_sr * MAX_DELAY_MS / 1_000.0) as usize + 2 * TAPS;
        let level = |i: usize| PARAMS[i].default;
        let mut fx = Self {
            sr,
            max_sr,
            values: PARAMS.map(|p| p.default),
            primed: false,
            detune: Smoothed::new(level(1)),
            delay: Smoothed::new(level(2)),
            depth: Smoothed::new(level(3)),
            width: Smoothed::new(level(5)),
            gain: Smoothed::new(10.0f32.powf(level(6) / 20.0)),
            direct: Smoothed::new(level(7)),
            smooth: 1.0,
            slow: 1.0,
            line: Line::new(room),
            sinc: Sinc::new(),
            dec: Decimator::new(sr, max_sr),
            // Leitung bei hoechstens 18 kHz, mit Platz fuer Vergleich und Sprung.
            low: Line::new((18.0 * (MAX_DELAY_MS + MATCH_MS + 2.0 * RANGE_MS)) as usize),
            low_count: 0,
            now: 0,
            voices: [Voice {
                drift: 0.0,
                old: 0.0,
                fade: 0.0,
                phase: 0.0,
                level: 0.0,
                place: 0.0,
            }; VOICES],
            search_wait: 0,
        };
        fx.set_sample_rate(sr);
        fx
    }

    fn count(&self) -> usize {
        self.values[0] as usize + 2
    }

    fn wanted_level(&self, voice: usize) -> f32 {
        if voice < self.count() { 1.0 } else { 0.0 }
    }

    /// Die dritte von drei Stimmen sitzt in der Mitte.
    fn wanted_place(&self, voice: usize) -> f32 {
        if voice == 2 && self.count() == 3 {
            0.0
        } else {
            PAN[voice]
        }
    }

    /// Sprungweite in Samples, bei der das Signal um `delay` am besten zu sich selbst passt.
    /// `later` vergleicht mit juengerem Signal, sonst mit aelterem.
    fn best_jump(&self, delay: f32, later: bool) -> f32 {
        let factor = self.dec.factor() as f32;
        let ms = self.sr / factor / 1_000.0;
        let (short, long) = ((MIN_JUMP_MS * ms) as usize, (RANGE_MS * ms) as usize);
        let len = (MATCH_MS * ms) as usize;
        let time = self.now as f64 - f64::from(delay);
        let wanted = self.dec.index_of(time).max(0.0) as u64 + len as u64 / 2;
        let ahead = if later { long as u64 + 1 } else { 0 };
        let end = wanted.min(self.low_count.saturating_sub(ahead));
        let first = end.wrapping_sub(len as u64);
        let base = self.low.window(first, len);
        let miss = |jump: usize| {
            let from = if later {
                first.wrapping_add(jump as u64)
            } else {
                first.wrapping_sub(jump as u64)
            };
            let other = self.low.window(from, len);
            let (mut error, mut energy) = (0.0f32, 1e-12f32);
            for (a, b) in base.iter().zip(other) {
                error += (a - b) * (a - b);
                energy += a * a + b * b;
            }
            error / energy
        };
        let (mut best, mut before, mut last) = ((f32::MAX, short), f32::MAX, f32::MAX);
        let mut around = (0.0, 0.0);
        for jump in short..=long {
            let m = miss(jump);
            if last < best.0 {
                best = (last, jump - 1);
                around = (before, m);
            }
            (before, last) = (last, m);
        }
        let off = if around.0 < f32::MAX {
            vertex(around.0, best.0, around.1)
        } else {
            0.0
        };
        (best.1 as f32 + off) * factor
    }

    /// Bewegt Stimme `i` ein Sample weiter und liefert ihren Klang.
    fn voice(&mut self, i: usize, base: f32, bend: f32, sway: f32, pace: f32) -> f32 {
        let range = RANGE_MS * self.sr / 1_000.0;
        let mut v = self.voices[i];
        v.phase = (v.phase + pace * PACE[i]).fract();
        let sway = sway * (1.0 + (TAU * (v.phase + 0.23 * i as f32)).sin());
        let place = base * SPREAD[i] + sway;
        // Tiefer heisst wachsende Verzoegerung: 1 - e^x, bei hoechstens 50 Cent reicht x + x^2 / 2.
        let x = bend * DETUNE[i];
        let step = -x * (1.0 + 0.5 * x);
        v.drift += step;
        v.old += step;
        let out_of_range = !(0.0..=range).contains(&v.drift);
        if out_of_range && v.fade <= 0.0 && self.search_wait == 0 {
            self.search_wait = SEARCH_GAP;
            let back = v.drift > 0.0;
            let jump = self.best_jump(place + v.drift, back);
            v.old = v.drift;
            v.drift += if back { -jump } else { jump };
            v.fade = 1.0;
        }
        let read = |drift: f32| {
            let most = (self.line.len() - TAPS) as f32;
            let delay = (place + drift).clamp(TAPS as f32 / 2.0, most);
            let whole = delay.ceil();
            let at = self.now.wrapping_sub(whole as u64);
            self.line.read(at, &self.sinc.kernel(whole - delay))
        };
        let mut out = read(v.drift);
        if v.fade > 0.0 {
            out += (read(v.old) - out) * v.fade * v.fade * (3.0 - 2.0 * v.fade);
            v.fade -= 1_000.0 / (FADE_MS * self.sr);
        }
        self.voices[i] = v;
        out
    }

    fn snap(&mut self) {
        for s in [
            &mut self.detune,
            &mut self.delay,
            &mut self.depth,
            &mut self.width,
            &mut self.gain,
            &mut self.direct,
        ] {
            s.snap();
        }
        for i in 0..VOICES {
            self.voices[i] = Voice {
                // In der Mitte beginnen, dann kommt der erste Sprung fuer beide Richtungen spaet.
                drift: 0.5 * RANGE_MS * self.sr / 1_000.0,
                old: 0.0,
                fade: 0.0,
                phase: 0.0,
                level: self.wanted_level(i),
                place: self.wanted_place(i),
            };
        }
    }
}

impl Effect for Doubler {
    fn reset(&mut self) {
        self.line.clear();
        self.low.clear();
        self.dec.reset();
        (self.now, self.low_count, self.search_wait) = (0, 0, 0);
        self.primed = false;
        self.snap();
    }

    /// Loescht den Zustand und allokiert nicht.
    fn set_sample_rate(&mut self, sr: f32) {
        if !sr.is_finite() {
            return;
        }
        self.sr = sr.clamp(MIN_SR, self.max_sr);
        self.smooth = coef(0.02, self.sr);
        self.slow = coef(0.2, self.sr);
        self.dec.set_sample_rate(self.sr);
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.primed {
            self.snap();
            self.primed = true;
        }
        let ms = self.sr / 1_000.0;
        let pace = self.values[4] / self.sr;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r].map(|v| sanitize(v).clamp(-MAX_INPUT, MAX_INPUT));
            let middle = 0.5 * (x[0] + x[1]);
            self.line.put(self.now, middle);
            if let Some(low) = self.dec.push(middle) {
                self.low.put(self.low_count, low);
                self.low_count += 1;
            }
            let k = self.smooth;
            let bend = self.detune.next(k) * LN_2 / 1_200.0;
            let base = self.delay.next(self.slow) * ms;
            let sway = self.depth.next(self.slow) * MOVE_MS * ms;
            let width = self.width.next(k);
            let gain = self.gain.next(k);
            let direct = self.direct.next(k);
            let mut wet = [0.0f32; 2];
            for i in 0..VOICES {
                let wanted = self.wanted_level(i);
                let level = self.voices[i].level + (wanted - self.voices[i].level) * k;
                self.voices[i].level = level;
                // Eine ausklingende Stimme bleibt, wo sie ist, eine stumme springt.
                if level < 1e-4 {
                    self.voices[i].place = self.wanted_place(i);
                } else if wanted > 0.0 {
                    self.voices[i].place += (self.wanted_place(i) - self.voices[i].place) * k;
                }
                let place = self.voices[i].place;
                if level < 1e-4 && wanted == 0.0 {
                    continue;
                }
                let v = self.voice(i, base, bend, sway, pace) * level;
                // Gleiche Leistung an jedem Platz.
                wet[0] += v * (0.5 - 0.5 * place * width).max(0.0).sqrt();
                wet[1] += v * (0.5 + 0.5 * place * width).max(0.0).sqrt();
            }
            self.search_wait = self.search_wait.saturating_sub(1);
            *l = sanitize(x[0] * direct + wet[0] * gain);
            *r = sanitize(x[1] * direct + wet[1] * gain);
            self.now += 1;
        }
    }
}

impl RackEffect for Doubler {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(param) = PARAMS.get(index) else {
            return;
        };
        let Some(value) = param.accept(value) else {
            return;
        };
        self.values[index] = value;
        let jump = !self.primed;
        match index {
            1 => self.detune.set(value, param.min, param.max, jump),
            2 => self.delay.set(value, param.min, param.max, jump),
            3 => self.depth.set(value, param.min, param.max, jump),
            5 => self.width.set(value, param.min, param.max, jump),
            6 => self.gain.set(10.0f32.powf(value / 20.0), 0.0, 2.0, jump),
            7 => self.direct.set(value, param.min, param.max, jump),
            _ => {}
        }
    }

    fn silent_gap_ms(&self) -> f32 {
        MAX_DELAY_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::rack::tuner::probe::{self, *};
    use crate::testutil::SR;

    #[test]
    fn passes_the_shared_checks() {
        checks::check(|sr| Box::new(Doubler::new(sr)));
    }

    #[test]
    fn the_jump_is_a_whole_number_of_periods() {
        for later in [false, true] {
            let mut fx = Doubler::new(48_000.0);
            let mut l: Vec<f32> = (0..9_600)
                .map(|i| (TAU * i as f32 / 210.0).sin() * 0.5)
                .collect();
            let mut r = l.clone();
            fx.process(&mut l, &mut r);
            let periods = fx.best_jump(1_500.0, later) / 210.0;
            assert!((periods - periods.round()).abs() < 0.005, "{periods}");
        }
    }

    #[test]
    fn doubler_detunes_each_side_for_good() {
        let x = voice(SR, 6.0, |_| 220.0);
        let mut fx = Doubler::new(SR);
        // Nur die Stimmen, 30 Cent, ohne Bewegung.
        for (i, v) in [(1, 30.0), (3, 0.0), (6, 0.0), (7, 0.0)] {
            fx.set_param(i, v);
        }
        let (l, r) = run(&mut fx, &x);
        for (out, want) in [(&l, -30.0), (&r, 30.0)] {
            for from in [48_000, 96_000, 192_000] {
                let part = &out[from..from + 96_000];
                let off = cents_off(part, SR, 220.0 * (want / 1_200.0_f64).exp2());
                println!("Doubler Soll {want:+} Cent, Fehler {off:.2} Cent");
                assert!(off.abs() < 1.5, "{want} ab {from}: {off}");
            }
            let quiet = out[24_000..]
                .chunks(2_400)
                .map(rms)
                .fold(f64::MAX, f64::min);
            assert!(db(quiet / rms(&x)) > -3.0, "Loch an der Naht: {quiet}");
        }
    }

    #[test]
    fn doubler_direct_signal_has_no_latency_and_width_zero_is_mono() {
        let mut x = vec![0.0; 9_600];
        x[0] = 1.0;
        let mut fx = Doubler::new(SR);
        let (l, _) = run(&mut fx, &x);
        assert_eq!((fx.latency_samples(), l[0]), (0, 1.0));
        assert!(l[1..480].iter().all(|v| v.abs() < 1e-6));
        assert!(l[480..].iter().any(|v| v.abs() > 0.05));
        let mut fx = Doubler::new(SR);
        for (i, v) in [(0, 2.0), (5, 0.0)] {
            fx.set_param(i, v);
        }
        let (l, r) = run(&mut fx, &voice(SR, 0.5, |_| 200.0));
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(Doubler::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn moving_a_knob_does_not_click() {
        check_knobs(|| Box::new(Doubler::new(SR)));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| {
            let mut fx = Doubler::new(sr);
            fx.set_param(0, 2.0);
            fx.set_param(1, 50.0);
            Box::new(fx)
        });
    }
}
