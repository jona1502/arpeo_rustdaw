//! Clip an das Projekt Tempo anpassen: Rechnung, Dateiname, Planung und Schnittstelle zur app,
//! ohne gpui.
//!
//! Der Ablauf: Die Shell fragt das Original Tempo des Clips (Vorgabe aus Dateiname und
//! Tempo Erkennung, siehe [`prefill_bpm`]) und den Algorithmus. Ein Hintergrund Task lässt den
//! [`ClipStretcher`] der app die Datei dehnen und neu schreiben, danach liest die Leseschicht
//! die neue Datei, [`plan_stretch`] trägt sie als neues Asset ein und baut den Edit. Die
//! Original Datei bleibt unberührt.

use std::path::{Path, PathBuf};

use rustdaw_model::{ClipId, Project};

use crate::song::import::{AssetTable, AudioInfo};
use crate::timeline::edit::ReplaceClipEdit;

/// Kleinstes und größtes Verhältnis, das die Dehnung annimmt (wie `rustdaw_dsp::timestretch`).
pub const MIN_RATIO: f64 = 0.25;
/// Siehe [`MIN_RATIO`].
pub const MAX_RATIO: f64 = 4.0;

/// Welches Verfahren dehnt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StretchAlgo {
    /// WSOLA, gut für Schlagzeug und Loops.
    Beats,
    /// Phasen Vocoder, gut für Akkorde und Flächen.
    #[default]
    Tonal,
}

impl StretchAlgo {
    /// Beschriftung im Fenster.
    pub fn label(self) -> &'static str {
        match self {
            Self::Beats => "Beats (WSOLA)",
            Self::Tonal => "Tonal (Phase Vocoder)",
        }
    }

    /// Kurzname für den Dateinamen.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Beats => "beats",
            Self::Tonal => "tonal",
        }
    }
}

/// Verhältnis neue durch alte Dauer: `source_bpm / project_bpm`. `None` bei ungültigen Tempi oder
/// einem Verhältnis außerhalb von [`MIN_RATIO`] bis [`MAX_RATIO`].
pub fn stretch_ratio(source_bpm: f64, project_bpm: f64) -> Option<f64> {
    let _ = (source_bpm, project_bpm);
    None
}

/// Name der gedehnten Datei: `<Name>-<von>to<nach>bpm-<Algorithmus>-<eindeutig>.wav`, der
/// Name ohne Zeichen außer Buchstaben, Ziffern, `-` und `_`.
pub fn stretched_file_name(
    stem: &str,
    source_bpm: f64,
    project_bpm: f64,
    algo: StretchAlgo,
    unique: u64,
) -> String {
    let _ = (stem, source_bpm, project_bpm, algo, unique);
    String::new()
}

/// Tempo aus dem Dateinamen ("loop_128bpm.wav", "Drums 93.5 BPM"), 30 bis 300.
pub fn bpm_from_name(name: &str) -> Option<f64> {
    let _ = name;
    None
}

/// Vorgabe im Fenster: ein Tempo im Dateinamen gilt vor der Schätzung aus dem Audio.
pub fn prefill_bpm(name: &str, estimate: Option<f64>) -> Option<f64> {
    let _ = (name, estimate);
    None
}

/// Dehnt Dateien. Die app setzt das Trait um, `ui` liest und schreibt nie selbst Dateien. Der
/// Aufruf darf lange blockieren, die Oberfläche ruft ihn nur aus einem Hintergrund Task.
pub trait ClipStretcher: Send + Sync {
    /// Dehnt `source` um `ratio` (neue durch alte Dauer), schreibt eine neue Datei namens
    /// `file_name` in den eigenen Ordner und gibt ihren Pfad zurück.
    fn stretch(
        &self,
        source: &Path,
        ratio: f64,
        algo: StretchAlgo,
        file_name: &str,
    ) -> Result<PathBuf, String>;
}

/// Dehnung, die nichts tut. Vorgabe, bis die app eine echte einspeist.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoStretcher;

impl ClipStretcher for NoStretcher {
    fn stretch(
        &self,
        _source: &Path,
        _ratio: f64,
        _algo: StretchAlgo,
        _file_name: &str,
    ) -> Result<PathBuf, String> {
        Err("keine Zeit Dehnung angeschlossen".to_owned())
    }
}

/// Trägt die gedehnte Datei als neues Asset ein und baut den Edit für `clip`. `None`, wenn es
/// keinen Audio Clip gibt oder das Verhältnis ungültig ist.
pub fn plan_stretch(
    project: &Project,
    assets: &mut AssetTable,
    clip: ClipId,
    path: PathBuf,
    info: AudioInfo,
    ratio: f64,
) -> Option<ReplaceClipEdit> {
    let _ = (project, assets, clip, path, info, ratio);
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use rustdaw_model::{
        AssetId, Clip, ClipContent, Fades, PPQ, Rgb, Tick, Track, TrackId, TrackKind,
    };

    #[test]
    #[ignore = "bis zur Umsetzung"]
    fn the_ratio_is_source_over_project_tempo() {
        let r = stretch_ratio(100.0, 120.0).unwrap();
        assert!((r - 100.0 / 120.0).abs() < 1e-12);
        assert_eq!(stretch_ratio(120.0, 120.0), Some(1.0));
        assert_eq!(stretch_ratio(240.0, 120.0), Some(2.0));
    }

    #[test]
    #[ignore = "bis zur Umsetzung"]
    fn invalid_or_extreme_tempi_give_no_ratio() {
        for (s, p) in [
            (0.0, 120.0),
            (120.0, 0.0),
            (-1.0, 120.0),
            (f64::NAN, 120.0),
            (120.0, f64::INFINITY),
            (30.0, 200.0),
            (400.0, 60.0),
        ] {
            assert_eq!(stretch_ratio(s, p), None, "{s} {p}");
        }
    }

    #[test]
    #[ignore = "bis zur Umsetzung"]
    fn the_file_name_carries_tempi_algorithm_and_a_unique_part() {
        assert_eq!(
            stretched_file_name("loop", 100.0, 120.0, StretchAlgo::Tonal, 42),
            "loop-100to120bpm-tonal-42.wav"
        );
        assert_eq!(
            stretched_file_name("a/b c", 99.5, 120.0, StretchAlgo::Beats, 7),
            "a_b_c-99.5to120bpm-beats-7.wav"
        );
        assert_ne!(
            stretched_file_name("x", 100.0, 120.0, StretchAlgo::Tonal, 1),
            stretched_file_name("x", 100.0, 120.0, StretchAlgo::Tonal, 2)
        );
    }

    #[test]
    #[ignore = "bis zur Umsetzung"]
    fn a_tempo_in_the_file_name_is_found() {
        assert_eq!(bpm_from_name("loop_128bpm.wav"), Some(128.0));
        assert_eq!(bpm_from_name("Drums 93.5 BPM.wav"), Some(93.5));
        assert_eq!(bpm_from_name("amen-170-bpm"), Some(170.0));
        assert_eq!(bpm_from_name("kick.wav"), None);
        assert_eq!(bpm_from_name("track 7.wav"), None);
        assert_eq!(bpm_from_name("x_20bpm.wav"), None);
    }

    #[test]
    #[ignore = "bis zur Umsetzung"]
    fn the_prefill_prefers_the_name_then_the_estimate() {
        assert_eq!(prefill_bpm("loop_128bpm.wav", Some(100.0)), Some(128.0));
        assert_eq!(prefill_bpm("loop.wav", Some(100.0)), Some(100.0));
        assert_eq!(prefill_bpm("loop.wav", None), None);
    }

    #[test]
    #[ignore = "bis zur Umsetzung"]
    fn planning_registers_the_new_file_and_undo_restores_the_old_one() {
        let mut p = Project::new("T");
        let mut t = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        let original = Clip {
            id: ClipId(1),
            start: Tick(0),
            length: Tick(4 * PPQ),
            offset: Tick::ZERO,
            name: "Loop".to_owned(),
            color: None,
            content: ClipContent::Audio {
                asset: AssetId(0),
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        };
        t.clips = vec![original.clone()];
        p.tracks = vec![t];
        let mut assets = AssetTable::seeded_from(&p);
        let old = assets.register(crate::song::import::AssetInfo {
            path: PathBuf::from("/a/loop.wav"),
            duration_seconds: 2.0,
            nominal_ticks: Tick(4 * PPQ),
            peaks: vec![0.5],
            detail: None,
        });
        assert_eq!(old, AssetId(1));
        let info = AudioInfo {
            duration_seconds: 1.0,
            peaks: vec![0.5],
            detail: None,
        };
        let edit = plan_stretch(
            &p,
            &mut assets,
            ClipId(1),
            PathBuf::from("/s/loop-stretched.wav"),
            info,
            0.5,
        )
        .expect("edit");
        edit.apply_project(&mut p);
        let c = &p.tracks[0].clips[0];
        assert_eq!(c.length, Tick(2 * PPQ));
        let ClipContent::Audio { asset, .. } = c.content else {
            panic!("audio")
        };
        assert_eq!(
            assets.get(asset).map(|a| a.path.clone()),
            Some(PathBuf::from("/s/loop-stretched.wav"))
        );
        assert!(assets.get(old).is_some(), "original stays registered");
        edit.revert_project(&mut p);
        assert_eq!(p.tracks[0].clips[0], original);
    }
}
