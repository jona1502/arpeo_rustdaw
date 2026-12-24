//! Pruef Effekt fuer die Leitmelodie: zieht die tiefste Note, die er zur Zeit seines Ausgangs
//! kennt, als Pegel vom Signal ab. Er steckt unter der Art `Tuner` im Platz.

use rustdaw_dsp::effect::Effect;
use rustdaw_dsp::rack::cue::Cue;
use rustdaw_dsp::rack::{Param, RackEffect, RackKind, Unit};
use rustdaw_engine::InsertFx;

/// Moegliche Latenz in Frames.
#[allow(dead_code, reason = "nicht jeder Test, der ihn einbindet, braucht sie")]
pub const LATE: usize = 960;
/// Pegel je Halbton.
#[allow(dead_code, reason = "nicht jeder Test, der ihn einbindet, braucht ihn")]
pub const LEVEL: f32 = 0.002;
/// Spur, der er folgt.
pub const SOURCE: u32 = 4;

const PARAMS: [Param; 1] = [Param::linear("Pegel", (0.0, 1.0), 1.0, Unit::None)];

struct NoteProbe {
    line: Vec<(f32, f32)>,
    at: usize,
}

/// Eine Instanz mit `late` Frames Latenz.
pub fn probe(late: usize) -> InsertFx {
    let fx = NoteProbe {
        line: vec![(0.0, 0.0); late],
        at: 0,
    };
    InsertFx::rack(RackKind::Tuner, Box::new(fx))
}

impl Effect for NoteProbe {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, _: f32) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            if let Some(slot) = self.line.get_mut(self.at) {
                (*l, *r) = std::mem::replace(slot, (*l, *r));
                self.at = (self.at + 1) % self.line.len();
            }
        }
    }
}

impl RackEffect for NoteProbe {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }
    fn set_param(&mut self, _: usize, _: f32) {}
    fn latency_samples(&self) -> usize {
        self.line.len()
    }
    fn max_latency_samples(&self) -> usize {
        self.line.len()
    }
    fn cue_source(&self) -> Option<u32> {
        Some(SOURCE)
    }
    fn process_cued(&mut self, left: &mut [f32], right: &mut [f32], cue: &Cue) {
        self.process(left, right);
        let late = self.line.len() as i64;
        for (i, (l, r)) in left.iter_mut().zip(right).enumerate() {
            let notes = cue.notes(i as i64 - late);
            if notes != 0 {
                let level = notes.trailing_zeros() as f32 * LEVEL;
                (*l, *r) = (*l - level, *r - level);
            }
        }
    }
}
