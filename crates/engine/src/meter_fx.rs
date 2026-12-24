//! Der Lautheitsmesser im Insert Platz (ADR 0076): laesst das Signal durch und reicht eine Kopie
//! an den Messthread der `app`.
//!
//! Ring und Marken sind die des Master Abgriffs ([`crate::tap`]). Er entsteht mit der Instanz auf
//! der Sendeseite (`CommandSender::collect_meters`) und nur dort: Export, Bounce und Einfrieren
//! bauen Instanzen ohne Ring, sie kosten nichts.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustdaw_dsp::effect::Effect;
use rustdaw_dsp::rack::RackEffect;
use rustdaw_dsp::rack::loudness::Loudness;

use crate::insert::InsertTarget;
use crate::tap::{Lane, MasterTap, TAP_FRAMES, lane};

/// Leseseite eines Lautheitsmessers, der gerade in einen Platz gesetzt wurde.
#[derive(Debug)]
pub struct SlotMeter {
    pub target: InsertTarget,
    pub slot: usize,
    /// Die Frames des Platzes.
    pub tap: MasterTap,
    keep: Arc<AtomicBool>,
}

impl SlotMeter {
    /// Ob die Werte Start und Sprung ueberleben sollen ("Werte behalten"), aus jedem Thread.
    pub fn keeps(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.keep)
    }
}

/// Die Instanz im Platz.
#[derive(Debug, Default)]
pub struct MeterFx {
    fx: Loudness,
    lane: Option<Lane>,
    keep: Arc<AtomicBool>,
    /// Stelle im Song fuer das naechste Stueck: Tick, Ticks je Frame und Latenz davor.
    at: Option<(f64, f64, usize)>,
}

impl MeterFx {
    /// Eine Instanz mit Ring, ausserhalb des Audio Threads.
    pub(crate) fn tapped(sample_rate: f32, target: InsertTarget, slot: usize) -> (Self, SlotMeter) {
        let (lane, tap) = lane(sample_rate, TAP_FRAMES);
        let fx = Self {
            lane: Some(lane),
            ..Self::default()
        };
        let keep = Arc::clone(&fx.keep);
        let meter = SlotMeter {
            target,
            slot,
            tap,
            keep,
        };
        (fx, meter)
    }

    /// Merkt die Stelle des naechsten Stuecks. Erst mit ihm entsteht eine Marke: eine schlafende
    /// Kette bekommt weiter Stellen, aber keine Frames.
    pub(crate) fn locate(&mut self, tick: f64, ticks_per_frame: f64, late: usize) {
        self.at = Some((tick, ticks_per_frame, late));
    }

    pub(crate) fn set_param(&mut self, index: usize, value: f32) {
        self.fx.set_param(index, value);
        self.keep.store(self.fx.keeps(), Ordering::Relaxed);
    }

    pub(crate) fn silent_gap_ms(&self) -> f32 {
        self.fx.silent_gap_ms()
    }

    /// Laesst das Stueck durch und kopiert es in den Ring, ohne Allokation, Sperre oder Panic.
    pub(crate) fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.fx.process(left, right);
        if let Some(lane) = &mut self.lane {
            if let Some((tick, ticks_per_frame, late)) = self.at.take() {
                lane.mark(tick, ticks_per_frame, late);
            }
            lane.write_pair(left, right);
        }
    }
}
