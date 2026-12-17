//! Spektrum des angeforderten Insert Platzes fuer das EQ Fenster (ADR 0050).
//!
//! Der [`SpectrumPort`] besitzt die Leseseite des Analyse Abgriffs der Engine
//! ([`rustdaw_engine::AnalysisTap`]) und liegt im Thread der Oberflaeche. Bei jedem Abruf leert
//! er den Ring, haengt Eingang und Ausgang an je einen [`SpectrumAnalyzer`] (4096 Punkte, Hann,
//! dBFS) und liefert, wenn seit dem letzten Bild mindestens ein Hop neuer Samples da ist, ein
//! neues [`Spectrum`]. Die FFT laeuft also nie im Audio Thread. Ist die Oberflaeche zu langsam,
//! verwirft die Engine Frames und zaehlt sie ([`SpectrumPort::dropped_frames`]), der Audio
//! Thread wartet nie.

use rustdaw_analysis::spectrum::SpectrumAnalyzer;
use rustdaw_engine::{AnalysisTap, InsertTarget};

/// Frames je Lesegang, ein Vielfaches der Stueckgroessen der Engine.
const READ_FRAMES: usize = 4096;

/// Ein Bild: Pegel in dBFS je FFT Bin (0 Hz bis Nyquist), vor und nach dem Platz.
#[derive(Clone, Debug, PartialEq)]
pub struct Spectrum {
    /// Rate der Engine in Hz.
    pub sample_rate: f32,
    /// Eingang des Platzes.
    pub pre_db: Vec<f32>,
    /// Ausgang des Platzes.
    pub post_db: Vec<f32>,
}

/// Leseseite des Abgriffs mit den Rechnern.
pub struct SpectrumPort {
    tap: AnalysisTap,
    pre: SpectrumAnalyzer,
    post: SpectrumAnalyzer,
    read: Vec<f32>,
    pre_buf: Vec<f32>,
    post_buf: Vec<f32>,
}

impl SpectrumPort {
    /// Ein Port fuer den Abgriff einer Engine.
    pub fn new(tap: AnalysisTap) -> Self {
        Self {
            tap,
            pre: SpectrumAnalyzer::new(),
            post: SpectrumAnalyzer::new(),
            read: vec![0.0; 2 * READ_FRAMES],
            pre_buf: Vec::with_capacity(READ_FRAMES),
            post_buf: Vec::with_capacity(READ_FRAMES),
        }
    }

    /// Fordert den Platz an, `None` schaltet den Abgriff aus. Bei einem anderen Platz als zuvor
    /// werden altes Audio und alte Samples verworfen.
    pub fn set_request(&mut self, request: Option<(InsertTarget, usize)>) {
        if self.tap.request() == request {
            return;
        }
        self.tap.set_request(request);
        while self.tap.read(&mut self.read) > 0 {}
        self.pre.reset();
        self.post.reset();
    }

    /// Die zuletzt angeforderte Stelle.
    pub fn request(&self) -> Option<(InsertTarget, usize)> {
        self.tap.request()
    }

    /// Frames, die die Engine wegen eines vollen Rings verworfen hat.
    pub fn dropped_frames(&self) -> u64 {
        self.tap.dropped_frames()
    }

    /// Leert den Ring und liefert ein neues Bild, wenn eines faellig ist.
    pub fn poll(&mut self) -> Option<Spectrum> {
        self.tap.request()?;
        loop {
            let frames = self.tap.read(&mut self.read);
            if frames == 0 {
                break;
            }
            self.pre_buf.clear();
            self.post_buf.clear();
            for f in self.read.as_chunks::<2>().0.iter().take(frames) {
                self.pre_buf.push(f[0]);
                self.post_buf.push(f[1]);
            }
            self.pre.push(&self.pre_buf);
            self.post.push(&self.post_buf);
        }
        if !(self.pre.ready() && self.post.ready()) {
            return None;
        }
        let pre_db = self.pre.compute().to_vec();
        let post_db = self.post.compute().to_vec();
        Some(Spectrum {
            sample_rate: self.tap.sample_rate(),
            pre_db,
            post_db,
        })
    }
}
