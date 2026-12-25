//! Dateien für den Sampler einer Spur (ADR 0077): im Hintergrund lesen und in die Datei Tabelle
//! eintragen. Den Klang der Spur setzt die Shell, sie führt den Verlauf.

use super::*;
use crate::song::import::{AssetInfo, AudioInfo, Probed, length_in_ticks};
use crate::tempo_detect::TempoDetector;

/// Eine Datei für den Sampler einer Spur, fertig gelesen.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleRead {
    /// Die Spur.
    pub track: TrackId,
    /// Die Datei oder warum sie nicht geht.
    pub probed: Probed,
    /// Vorschlag für den Grundton als MIDI Note mit Nachkommastellen.
    pub root: Option<f32>,
}

impl SongPage {
    /// Liest `path` für den Sampler der Spur im Hintergrund, samt Vorschlag für den Grundton.
    /// Danach folgt [`SongEvent::SampleRead`].
    pub fn read_sample(
        &mut self,
        track: TrackId,
        path: PathBuf,
        detector: Arc<dyn TempoDetector>,
        cx: &mut Context<Self>,
    ) {
        let probe = self.probe.clone();
        let work = async move {
            let probed = probe_files(probe.as_ref(), std::slice::from_ref(&path));
            let root = detector.root_note(&path).ok();
            (probed, root)
        };
        self.background_job(
            work,
            move |_, (probed, root), cx| {
                if let Some(probed) = probed.into_iter().next() {
                    let read = Box::new(SampleRead {
                        track,
                        probed,
                        root,
                    });
                    cx.emit(SongEvent::SampleRead(read));
                }
            },
            cx,
        );
    }

    /// Trägt eine gelesene Datei in die Tabelle ein. Der Aufrufer muss sie im selben Zug benutzen,
    /// sonst räumt der nächste Edit sie weg.
    pub fn add_asset(&mut self, path: PathBuf, info: AudioInfo) -> AssetId {
        let seconds = info.duration_seconds;
        self.assets.borrow_mut().register(AssetInfo {
            path,
            duration_seconds: seconds,
            nominal_ticks: length_in_ticks(&self.project, Tick::ZERO, seconds),
            peaks: info.peaks,
            detail: info.detail,
        })
    }

    /// Pfad der Datei `asset`, `None`, wenn sie nicht in der Tabelle steht.
    pub fn asset_path(&self, asset: AssetId) -> Option<PathBuf> {
        self.assets.borrow().get(asset).map(|a| a.path.clone())
    }

    /// Grobe Spitzenwerte der Datei `asset`, leer, wenn sie sich nicht lesen ließ.
    pub fn asset_peaks(&self, asset: AssetId) -> Vec<f32> {
        let assets = self.assets.borrow();
        assets.get(asset).map_or_else(Vec::new, |a| a.peaks.clone())
    }
}
