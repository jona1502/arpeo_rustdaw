//! Pruef Effekt, dessen Latenz einem Regler folgt (ADR 0074): eine reine Verzoegerung, mit
//! "Live" ohne. Er steckt unter der Art `Tuner` im Platz.

use rustdaw_dsp::effect::Effect;
use rustdaw_dsp::rack::{Param, RackEffect, RackKind, Unit};
use rustdaw_engine::InsertFx;

/// Latenz ohne "Live" in Frames.
pub const LATE: usize = 960;
/// Art, unter der er im Platz steckt.
pub const KIND: RackKind = RackKind::Tuner;
/// Der Regler "Live".
pub const LIVE: u8 = 1;

const PARAMS: [Param; 2] = [
    Param::linear("Pegel", (0.0, 2.0), 1.0, Unit::None),
    Param::choice("Live", &["Aus", "An"], 0).with_latency(),
];

struct Switched {
    live: bool,
    line: Vec<(f32, f32)>,
    at: usize,
}

/// Eine Instanz, zu Beginn ohne "Live".
pub fn switched() -> InsertFx {
    let fx = Switched {
        live: false,
        line: vec![(0.0, 0.0); LATE],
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
            return;
        }
        for (l, r) in left.iter_mut().zip(right) {
            (*l, *r) = std::mem::replace(&mut self.line[self.at], (*l, *r));
            self.at = (self.at + 1) % LATE;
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
        }
    }
    fn latency_samples(&self) -> usize {
        if self.live { 0 } else { LATE }
    }
    fn max_latency_samples(&self) -> usize {
        LATE
    }
}
