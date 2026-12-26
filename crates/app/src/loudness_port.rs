//! Port der Oberfläche für die Master Lautheit ([`rustdaw_ui::master_loudness::MasterLoudness`]).
//!
//! [`UiLoudness`] reicht den [`LoudnessReader`] des [`BridgeCore`] an den Master Kanal des
//! Vollbild Mixers. Der Messthread startet erst beim ersten [`MasterLoudness::read`], also erst,
//! wenn der Vollbild Mixer zum ersten Mal offen ist: ohne ihn misst niemand. Danach liest der
//! Port nur noch den Leser (lock frei, ohne den Kern zu leihen). Der Leser bleibt über einen
//! Wechsel der Engine gültig, denn `BridgeCore::adopt` hängt den Abgriff der neuen Engine an
//! denselben Messthread und Leser.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;

use rustdaw_model::Tick;
use rustdaw_ui::loudness::{LoudnessFrame, TracePoint};
use rustdaw_ui::master_loudness::{LoudnessView, MasterLoudness};

use crate::bridge::BridgeCore;
use crate::loudness::{LoudnessReader, LoudnessReading, LoudnessReport};

/// Die Werte der Messung für die Oberfläche: Werte ohne Messung (`-inf`, NaN) werden `None`.
pub fn view_of(reading: LoudnessReading) -> LoudnessView {
    let finite = |v: f64| v.is_finite().then_some(v as f32);
    LoudnessView {
        integrated_lufs: finite(reading.integrated_lufs),
        true_peak_dbtp: finite(reading.true_peak_dbtp),
        short_term_lufs: finite(reading.short_term_lufs),
        momentary_lufs: finite(reading.momentary_lufs),
    }
}

/// Die Werte des Lautheitsmessers für sein Fenster (ADR 0076).
pub fn frame_of(report: &LoudnessReport) -> LoudnessFrame {
    let finite = |v: f64| v.is_finite().then_some(v as f32);
    // Der Tick ist nie negativ, `as` rundet ab.
    let tick = |v: f64| Tick(v as u64);
    let r = &report.reading;
    let integrated = finite(r.integrated_lufs);
    LoudnessFrame {
        integrated,
        short: finite(r.short_term_lufs),
        momentary: finite(r.momentary_lufs),
        max_short: finite(r.max_short_term_lufs),
        max_momentary: finite(r.max_momentary_lufs),
        range: integrated.and(finite(r.range_lu)),
        true_peak: finite(r.true_peak_dbtp),
        peak_tick: report.peak_tick.map(tick),
        true_peaks: r.true_peaks_dbtp.map(finite),
        sample_peaks: r.sample_peaks_dbfs.map(finite),
        plr: r.plr().and_then(finite),
        psr: r.psr().and_then(finite),
        distribution: report.distribution.to_vec(),
        trace: report
            .trace
            .iter()
            .map(|p| TracePoint {
                momentary: p.momentary,
                short: p.short,
                peak: p.peak,
                peak_tick: Tick(p.peak_tick.into()),
            })
            .collect(),
    }
}

/// Port der Master Lautheit über dem Kern der Brücke.
pub struct UiLoudness {
    core: Rc<RefCell<BridgeCore>>,
    /// Der Leser, sobald der Messthread läuft.
    reader: OnceCell<LoudnessReader>,
}

impl UiLoudness {
    /// Port über `core`, ohne den Messthread schon zu starten.
    pub fn new(core: Rc<RefCell<BridgeCore>>) -> Self {
        Self {
            core,
            reader: OnceCell::new(),
        }
    }
}

impl MasterLoudness for UiLoudness {
    fn read(&self) -> LoudnessView {
        if let Some(reader) = self.reader.get() {
            return view_of(reader.read());
        }
        // Leiht gerade jemand den Kern (auf demselben Thread), startet der nächste Takt.
        let Ok(mut core) = self.core.try_borrow_mut() else {
            return LoudnessView::NONE;
        };
        view_of(self.reader.get_or_init(|| core.loudness()).read())
    }

    fn reset(&self) {
        // Ohne Messthread gibt es nichts zurückzusetzen, gestartet wird nur beim Lesen.
        if let Some(reader) = self.reader.get() {
            reader.request_reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::new_engine;

    fn port() -> (UiLoudness, Rc<RefCell<BridgeCore>>) {
        let (core, _engine) = BridgeCore::demo(48_000.0);
        let core = Rc::new(RefCell::new(core));
        (UiLoudness::new(Rc::clone(&core)), core)
    }

    #[test]
    fn readings_map_to_the_view_and_unmeasured_values_become_none() {
        let reading = LoudnessReading {
            integrated_lufs: -14.25,
            short_term_lufs: -12.0,
            momentary_lufs: -11.0,
            true_peak_dbtp: -0.5,
            dropped_frames: 3,
        };
        assert_eq!(
            view_of(reading),
            LoudnessView {
                integrated_lufs: Some(-14.25),
                true_peak_dbtp: Some(-0.5),
                short_term_lufs: Some(-12.0),
                momentary_lufs: Some(-11.0),
            }
        );
        assert_eq!(view_of(LoudnessReading::NONE), LoudnessView::NONE);
        let odd = LoudnessReading {
            integrated_lufs: f64::NAN,
            true_peak_dbtp: f64::INFINITY,
            short_term_lufs: f64::NEG_INFINITY,
            momentary_lufs: f64::NAN,
            ..reading
        };
        assert_eq!(view_of(odd), LoudnessView::NONE);
    }

    #[test]
    fn window_and_measurement_agree_on_the_width_of_points_and_bins() {
        assert_eq!(
            rustdaw_ui::loudness::TRACE_TICKS,
            crate::loudness_trace::TRACE_TICKS
        );
        assert_eq!(
            rustdaw_ui::loudness::DISTRIBUTION_BINS,
            rustdaw_analysis::DISTRIBUTION_BINS
        );
        let empty = frame_of(&LoudnessReport::default());
        assert_eq!((empty.integrated, empty.range), (None, None));
        assert!(empty.trace.is_empty() && empty.true_peak.is_none());
    }

    #[test]
    fn the_measuring_thread_starts_on_the_first_read() {
        let (port, core) = port();
        assert!(!core.borrow().loudness_running());
        assert_eq!(port.read(), LoudnessView::NONE);
        assert!(core.borrow().loudness_running());
    }

    #[test]
    fn reset_requests_a_reset_on_the_reader() {
        let (port, core) = port();
        port.read();
        let reader = core.borrow_mut().loudness();
        let before = reader.resets();
        port.reset();
        assert_eq!(reader.resets(), before + 1);
    }

    #[test]
    fn reset_before_any_read_starts_nothing() {
        let (port, core) = port();
        port.reset();
        assert!(!core.borrow().loudness_running());
    }

    #[test]
    fn the_port_survives_a_new_engine() {
        let (port, core) = port();
        port.read();
        let (_fresh, handle) = new_engine(96_000.0);
        core.borrow_mut().adopt(handle);
        // Derselbe Leser: der Rückstellwunsch des Ports kommt beim Kern an.
        let reader = core.borrow_mut().loudness();
        let before = reader.resets();
        port.reset();
        assert_eq!(reader.resets(), before + 1);
    }

    #[test]
    fn a_borrowed_core_does_not_panic() {
        let (port, core) = port();
        let _held = core.borrow_mut();
        assert_eq!(port.read(), LoudnessView::NONE);
        port.reset();
    }
}
