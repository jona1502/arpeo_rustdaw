//! Pruef Effekt, dessen Latenz einem Regler folgt (ADR 0074): eine reine Verzoegerung, mit
//! "Live" ohne. Mit einem Pegel klingt er in beiden Stellungen anders als das Trockensignal, dann
//! springt sein Ausgang beim Umschalten. Er steckt unter der Art `Tuner` im Platz.

use rustdaw_dsp::effect::Effect;
use rustdaw_dsp::rack::{Param, RackEffect, RackKind, Unit};
use rustdaw_engine::InsertFx;

/// Latenz ohne "Live" in Frames.
pub const LATE: usize = 960;
/// Art, unter der er im Platz steckt.
pub const KIND: RackKind = RackKind::Tuner;
/// Pegel ohne "Live", mit "Live" gilt der Kehrwert.
#[allow(dead_code, reason = "nicht jeder Test, der ihn einbindet, stellt ihn")]
pub const LEVEL: u8 = 0;
/// Der Regler "Live".
pub const LIVE: u8 = 1;

const PARAMS: [Param; 2] = [
    Param::linear("Pegel", (0.1, 10.0), 1.0, Unit::None),
    Param::choice("Live", &["Aus", "An"], 0).with_latency(),
];

struct Switched {
    /// Latenz ohne "Live" in Frames.
    late: usize,
    live: bool,
    level: f32,
    line: Vec<(f32, f32)>,
    at: usize,
}

/// Eine Instanz, zu Beginn ohne "Live".
#[allow(dead_code, reason = "nicht jeder Test, der ihn einbindet, braucht ihn")]
pub fn switched() -> InsertFx {
    delay(LATE)
}

/// Dieselbe Instanz mit einer anderen Latenz. Kein eigener Effekt ausser `Tune` wartet so lange.
pub fn delay(late: usize) -> InsertFx {
    let fx = Switched {
        late,
        live: false,
        level: 1.0,
        line: vec![(0.0, 0.0); late],
        at: 0,
    };
    InsertFx::rack(KIND, Box::new(fx))
}

impl Effect for Switched {
    fn reset(&mut self) {
        self.line.fill((0.0, 0.0));
    }
    fn set_sample_rate(&mut self, _: f32) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        // Mit "Live" steht die Leitung, danach fuellt sie sich erst wieder.
        if self.live {
            left.iter_mut().chain(right).for_each(|s| *s /= self.level);
            return;
        }
        for (l, r) in left.iter_mut().zip(right) {
            let (a, b) = std::mem::replace(&mut self.line[self.at], (*l, *r));
            (*l, *r) = (a * self.level, b * self.level);
            self.at = (self.at + 1) % self.late;
        }
    }
}

impl RackEffect for Switched {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }
    fn set_param(&mut self, index: usize, value: f32) {
        if index == usize::from(LIVE) {
            self.live = value >= 0.5;
        } else {
            self.level = value;
        }
    }
    fn latency_samples(&self) -> usize {
        if self.live { 0 } else { self.late }
    }
    fn max_latency_samples(&self) -> usize {
        self.late
    }
}
