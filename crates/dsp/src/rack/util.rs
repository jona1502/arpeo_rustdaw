//! Kleine Bausteine, die sich die Dynamik Effekte des Racks teilen.

use super::{Map, Param};
use crate::sanitize::flush_denormal;
use crate::smooth::{Ramp, coef, ramp_len};

/// Dauer eines Rechenschritts in Sekunden, 16 Samples bei 48 kHz.
const STEP_SECS: f32 = 1.0 / 3_000.0;
/// Zeitkonstante, mit der Regler zum neuen Wert gleiten.
const KNOB_SECS: f32 = 0.02;
/// Groesster Pegel im Detektor (+100 dB), haelt Quadrate endlich.
const MAX_KEY: f32 = 1e5;
/// Hoechste Spitze, bis zu der eine Anhebung reichen darf (-0,3 dB).
const CEILING: f32 = 0.966;

/// Abtastrate im sinnvollen Bereich, `None` bei einem unbrauchbaren Wert.
pub(super) fn valid_rate(sr: f32) -> Option<f32> {
    (sr.is_finite() && (8_000.0..=768_000.0).contains(&sr)).then_some(sr)
}

/// Pegel in dB, nach unten bei -120 dB begrenzt.
pub(super) fn level_db(level: f32) -> f32 {
    20.0 * level.clamp(1e-6, MAX_KEY).log10()
}

/// Verstaerkungsfaktor zu einem Wert in dB.
pub(super) fn db_gain(db: f32) -> f32 {
    (db * (std::f32::consts::LN_10 / 20.0)).exp()
}

/// Lauterer Kanal als Betrag, begrenzt auf einen Bereich, der sich quadrieren laesst.
pub(super) fn linked_peak(l: f32, r: f32) -> f32 {
    l.abs().max(r.abs()).min(MAX_KEY)
}

/// Sanfter Uebergang von 0 auf 1 fuer `x` zwischen 0 und 1.
pub(super) fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Absenkung in dB (0 oder negativ) fuer `over` dB ueber der Schwelle, mit weichem Knie.
pub(super) fn compress_db(over: f32, ratio: f32, knee: f32) -> f32 {
    let slope = 1.0 / ratio.max(1.0) - 1.0;
    if 2.0 * over <= -knee {
        0.0
    } else if 2.0 * over < knee {
        let x = over + knee * 0.5;
        slope * x * x / (2.0 * knee)
    } else {
        slope * over
    }
}

/// Geht einen Schritt zum Ziel, nach unten und nach oben verschieden schnell.
pub(super) fn follow(value: &mut f32, target: f32, down: f32, up: f32) {
    let k = if target < *value { down } else { up };
    *value = flush_denormal(*value + k * (target - *value));
}

/// Teilt den Strom in feste Rechenschritte, unabhaengig von der Blockgroesse des Aufrufers.
#[derive(Clone, Copy)]
pub(super) struct Steps {
    len: u32,
    left: u32,
}

impl Steps {
    pub(super) fn new(sr: f32) -> Self {
        Self {
            len: ramp_len(STEP_SECS, sr),
            left: 0,
        }
    }

    /// Schritte je Sekunde.
    pub(super) fn rate(self, sr: f32) -> f32 {
        sr / self.len as f32
    }

    /// Verstaerkung, die in genau einem Schritt zum neuen Wert gleitet.
    pub(super) fn ramp(self, value: f32) -> Ramp {
        Ramp::new(value, self.len)
    }

    /// Ein Sample weiter, wahr am Anfang eines Schritts.
    pub(super) fn tick(&mut self) -> bool {
        let start = self.left == 0;
        self.left = if start { self.len } else { self.left }.saturating_sub(1);
        start
    }
}

/// Setzt das Ziel einer Rampe, mit `jump` sofort.
pub(super) fn aim(ramp: &mut Ramp, target: f32, jump: bool) {
    ramp.set_target(target);
    if jump {
        ramp.snap();
    }
}

/// Reglerwerte, die in festen Schritten zum Ziel gleiten, logarithmische im Verhaeltnis.
///
/// Vor dem ersten Schritt nach dem Bau oder nach [`Knobs::restart`] springen sie, ein geladenes
/// Projekt klingt also vom ersten Sample an wie eingestellt.
#[derive(Clone)]
pub(super) struct Knobs<const N: usize> {
    table: &'static [Param; N],
    cur: [f32; N],
    target: [f32; N],
    coef: f32,
    fresh: bool,
}

impl<const N: usize> Knobs<N> {
    pub(super) fn new(table: &'static [Param; N], step_rate: f32) -> Self {
        let values = table.map(|p| p.default);
        Self {
            table,
            cur: values,
            target: values,
            coef: coef(KNOB_SECS, step_rate),
            fresh: true,
        }
    }

    pub(super) fn set(&mut self, index: usize, value: f32) {
        if let (Some(p), Some(t)) = (self.table.get(index), self.target.get_mut(index)) {
            *t = p.accept(value).unwrap_or(*t);
        }
    }

    /// Uebernimmt die Ziele eines anderen Satzes und springt beim naechsten Schritt dorthin.
    pub(super) fn restart(&mut self, from: &Self) {
        self.target = from.target;
        self.fresh = true;
    }

    /// Ein Schritt. Liefert, ob sich Werte bewegt haben und ob sie gesprungen sind.
    pub(super) fn advance(&mut self) -> (bool, bool) {
        let jump = std::mem::take(&mut self.fresh);
        let mut moved = jump;
        for ((cur, target), p) in self.cur.iter_mut().zip(self.target).zip(self.table) {
            if *cur == target {
                continue;
            }
            moved = true;
            let near = (target - *cur).abs() <= 1e-4 * (p.max - p.min).min(target.abs() + 1.0);
            *cur = if jump || near {
                target
            } else if p.map == Map::Log {
                *cur * (target / *cur).powf(self.coef)
            } else {
                *cur + (target - *cur) * self.coef
            };
        }
        (moved, jump)
    }

    pub(super) fn get(&self, index: usize) -> f32 {
        self.cur.get(index).copied().unwrap_or(0.0)
    }
}

/// Spitzenwert, der kurz gehalten wird und dann abfaellt. Ein stehender Ton, dessen
/// halbe Periode in das Halten passt, ergibt so einen fast ruhigen Wert.
#[derive(Clone, Copy)]
pub(super) struct Peak {
    value: f32,
    hold: u32,
    left: u32,
    decay: f32,
}

impl Peak {
    pub(super) fn new(hold_secs: f32, decay_secs: f32, sr: f32) -> Self {
        Self {
            value: 0.0,
            hold: ramp_len(hold_secs, sr),
            left: 0,
            decay: 1.0 - coef(decay_secs, sr),
        }
    }

    pub(super) fn feed(&mut self, level: f32) -> f32 {
        // Das Raster der Samples trifft die Spitzen eines Tons nie genau gleich hoch.
        if level >= self.value * 0.99 {
            self.value = level.max(self.value);
            self.left = self.hold;
        } else if self.left > 0 {
            self.left -= 1;
        } else {
            self.value = flush_denormal((self.value * self.decay).max(level));
        }
        self.value
    }
}

/// Schutz ohne Latenz: eine Anhebung darf Spitzen nur bis knapp unter 0 dB treiben. War schon
/// der Eingang lauter, gilt dessen Spitze. Ohne Anhebung greift er nie ein.
#[derive(Clone, Copy)]
pub(super) struct Guard {
    input: Peak,
    output: Peak,
}

impl Guard {
    pub(super) fn new(sr: f32) -> Self {
        let peak = Peak::new(0.01, 0.06, sr);
        Self {
            input: peak,
            output: peak,
        }
    }

    /// Faktor von 0 bis 1 fuer den Ausgang mit der Spitze `output`.
    pub(super) fn gain(&mut self, input: f32, output: f32) -> f32 {
        let limit = self.input.feed(input).max(CEILING);
        let peak = self.output.feed(output);
        if peak > limit { limit / peak } else { 1.0 }
    }
}

/// Messungen, die sich die Tests der Dynamik Effekte teilen.
#[cfg(test)]
pub(super) mod probe {
    use super::super::RackEffect;
    use super::db_gain;
    use crate::testutil::{SR, max_step, power_at, rms, sine, to_db};

    /// Samples zu einer Dauer in Sekunden.
    pub fn secs(s: f32) -> usize {
        (s * SR) as usize
    }

    /// Sinus mit der Spitze `db`.
    pub fn tone(freq: f32, db: f32, len: usize) -> Vec<f32> {
        scaled(&sine(freq, len), db)
    }

    pub fn scaled(x: &[f32], db: f32) -> Vec<f32> {
        x.iter().map(|v| v * db_gain(db)).collect()
    }

    /// Laesst `input` auf beiden Kanaelen laufen und liefert den linken.
    pub fn run(fx: &mut impl RackEffect, input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        fx.process(&mut l, &mut r);
        assert_eq!(l, r, "gleiche Kanaele bleiben gleich");
        l
    }

    /// Verstaerkung im letzten Viertel in dB.
    pub fn tail_gain(input: &[f32], out: &[f32]) -> f32 {
        let t = input.len() * 3 / 4;
        to_db(rms(&out[t..]) / rms(&input[t..]))
    }

    /// Verstaerkung nur bei `freq` in der zweiten Haelfte in dB.
    pub fn gain_at(input: &[f32], out: &[f32], freq: f32) -> f32 {
        let t = input.len() / 2;
        to_db((power_at(&out[t..], freq) / power_at(&input[t..], freq)).sqrt())
    }

    /// Der erste Ausschlag eines Impulses kommt ohne Verzoegerung.
    pub fn assert_no_latency(fx: &mut impl RackEffect) {
        assert_eq!(fx.latency_samples(), 0);
        let mut input = vec![0.0; 2_000];
        input[1_000] = 0.5;
        let out = run(fx, &input);
        assert!(out[..1_000].iter().all(|v| *v == 0.0));
        let loudest = (0..out.len()).max_by(|a, b| out[*a].abs().total_cmp(&out[*b].abs()));
        assert_eq!(loudest, Some(1_000));
    }

    /// Jeder Regler von der Vorgabe auf beide Grenzen gedreht: kein Sprung im Signal, der
    /// deutlich groesser ist als die Schritte des Tons vorher und nachher.
    pub fn assert_no_clicks<F: RackEffect>(build: impl Fn() -> F) {
        assert_no_clicks_on(&tone(330.0, -14.0, secs(0.3)), build);
    }

    /// Wie [`assert_no_clicks`] mit einem Signal, an dem der Effekt gerade arbeitet.
    pub fn assert_no_clicks_on<F: RackEffect>(input: &[f32], build: impl Fn() -> F) {
        let at = input.len() - secs(0.15) + 37;
        for (i, p) in build().params().iter().enumerate() {
            for value in [p.min, p.max] {
                let mut fx = build();
                let (mut a, mut b) = (input[..at].to_vec(), input[at..].to_vec());
                fx.process(&mut a, &mut input[..at].to_vec());
                fx.set_param(i, value);
                fx.process(&mut b, &mut input[at..].to_vec());
                let calm = max_step(&a[at - secs(0.075)..]).max(max_step(&b[b.len() / 2..]));
                let turn = [&a[at - 1..], &b[..]].concat();
                let step = max_step(&turn);
                assert!(
                    step < calm * 1.3 + 1e-3,
                    "{} auf {value}: {step} {calm}",
                    p.name
                );
            }
        }
    }
}
