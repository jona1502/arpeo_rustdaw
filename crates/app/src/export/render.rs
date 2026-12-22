//! Offline Rendering für den Export (ADR 0054): der Plan des Plan Bauers in einer eigenen
//! Engine, mit Inserts, Reglerwerten und Master.
//!
//! Die Engine wird aufgebaut wie die laufende: ihre Master Stufe bleibt unberührt (0,8), die
//! Master Lautstärke der Oberfläche wirkt danach als Faktor, wie in der Brücke. Trägt der Plan
//! eine Master Lautstärke Lane, gilt nur sie.

use std::fmt;

use rustdaw_io::AudioBuffer;
use rustdaw_model::{AssetId, Project, TrackId};

use crate::clip_loader::Source;
use crate::freeze::InsertSetting;
use crate::plan_build::AssetTiming;

/// Alles, was den Klang des Exports bestimmt.
#[derive(Clone, Copy, Debug)]
pub struct ExportJob<'a> {
    /// Das Projekt, wie die laufende Engine es bekommt (eingefrorene Spuren ersetzt).
    pub project: &'a Project,
    /// Dauer und Ticks der Audio Dateien.
    pub assets: &'a [AssetTiming],
    /// Abtastrate des Exports.
    pub sample_rate: u32,
    /// Belegte Insert Plätze je Spur mit Reglerwerten.
    pub inserts: &'a [(TrackId, Vec<InsertSetting>)],
    /// Belegte Insert Plätze des Masters.
    pub master_inserts: &'a [InsertSetting],
    /// Master Lautstärke der Oberfläche als linearer Faktor.
    pub master_gain: f32,
}

/// Wie lang die Datei wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    /// Genau so viele Frames.
    Exact(usize),
    /// Bis die Effekte ausgeklungen sind, mindestens der Bereich, höchstens
    /// [`MAX_TAIL_SECONDS`] darüber hinaus.
    Tail,
}

/// Warum nichts gerendert wurde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// Abgebrochen.
    Cancelled,
    /// Fehlgeschlagen, mit Meldung.
    Failed(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Abgebrochen"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// Liefert die Puffer der Audio Clips, im Speicher.
pub type Audio<'a> = dyn FnMut(AssetId) -> Option<Source> + 'a;

/// Der Bereich in Samples: der ganze Song (bis zum Ende des letzten Clips) oder die Schleife.
pub fn span(job: &ExportJob, loop_only: bool) -> Result<(u64, u64), RenderError> {
    let _ = (job, loop_only);
    Err(RenderError::Failed("noch nicht umgesetzt".into()))
}

/// Die Spuren, die eine Stem Datei bekommen (Index im Projekt): hörbar (Mute, Solo) und mit
/// eigenem Inhalt oder Inhalt, der in sie läuft.
pub fn stem_tracks(job: &ExportJob, span: (u64, u64), audio: &mut Audio) -> Vec<usize> {
    let _ = (job, span, audio);
    Vec::new()
}

/// Rendert den Bereich. `stem` `None` ist der Mix, sonst das Signal der Spur nach ihrem Fader.
/// `progress` bekommt Werte von 0 bis 1 und liefert `false`, um abzubrechen.
pub fn render(
    job: &ExportJob,
    stem: Option<usize>,
    span: (u64, u64),
    length: Length,
    audio: &mut Audio,
    progress: &dyn Fn(f32) -> bool,
) -> Result<AudioBuffer, RenderError> {
    let _ = (job, stem, span, length, audio, progress);
    Err(RenderError::Failed("noch nicht umgesetzt".into()))
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
