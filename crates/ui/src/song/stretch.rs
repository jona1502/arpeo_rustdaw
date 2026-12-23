//! Clip an das Projekt Tempo anpassen: Rechnung, Dateiname, Planung und Schnittstelle zur app,
//! ohne gpui.
//!
//! Der Ablauf: Die Shell fragt das Original Tempo des Clips (Vorgabe aus Dateiname und
//! Tempo Erkennung, siehe [`prefill_bpm`]) und den Algorithmus. Ein Hintergrund Task lässt den
//! [`ClipStretcher`] der app die Datei dehnen und neu schreiben, danach liest die Leseschicht
//! die neue Datei, [`plan_stretch`] trägt sie als neues Asset ein und baut den Edit. Die
//! Original Datei bleibt unberührt.

use std::path::{Path, PathBuf};

use rustdaw_model::{ClipContent, ClipId, Project, Tick};

use crate::song::import::{AssetInfo, AssetTable, AudioInfo, length_in_ticks};
use crate::timeline::edit::ReplaceClipEdit;
use crate::timeline::stretch::stretch_edit;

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
    if !(source_bpm.is_finite() && project_bpm.is_finite())
        || source_bpm <= 0.0
        || project_bpm <= 0.0
    {
        return None;
    }
    let ratio = source_bpm / project_bpm;
    (MIN_RATIO..=MAX_RATIO).contains(&ratio).then_some(ratio)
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
    let stem: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let stem = if stem.is_empty() {
        "audio".to_owned()
    } else {
        stem
    };
    format!(
        "{stem}-{}to{}bpm-{}-{unique}.wav",
        bpm_text(source_bpm),
        bpm_text(project_bpm),
        algo.slug()
    )
}

/// Tempo ohne Nachkomma, wenn es ganzzahlig ist, sonst mit einer Stelle.
fn bpm_text(bpm: f64) -> String {
    let rounded = (bpm * 10.0).round() / 10.0;
    if rounded.fract() == 0.0 {
        format!("{rounded:.0}")
    } else {
        format!("{rounded:.1}")
    }
}

/// Tempo aus dem Dateinamen ("loop_128bpm.wav", "Drums 93.5 BPM"), 30 bis 300.
pub fn bpm_from_name(name: &str) -> Option<f64> {
    let lower = name.to_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find("bpm") {
        let at = from + i;
        from = at + 3;
        // Zahl direkt vor "bpm", Trenner (Leerzeichen, - oder _) dazwischen erlaubt.
        let head = lower[..at].trim_end_matches([' ', '-', '_']);
        let start = head
            .rfind(|c: char| !(c.is_ascii_digit() || c == '.'))
            .map_or(0, |p| p + 1);
        if let Ok(bpm) = head[start..].parse::<f64>()
            && (30.0..=300.0).contains(&bpm)
        {
            return Some(bpm);
        }
    }
    None
}

/// Vorgabe im Fenster: ein Tempo im Dateinamen gilt vor der Schätzung aus dem Audio.
pub fn prefill_bpm(name: &str, estimate: Option<f64>) -> Option<f64> {
    bpm_from_name(name).or(estimate)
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

    /// Vergisst alle geschriebenen Dateien, ohne eine zu löschen: beim Wechsel des Projekts
    /// gehören sie zum alten, sie darf kein Aufräumen mehr anfassen.
    fn forget_all(&self) {}

    /// Löscht gedehnte Dateien, die `stretch` geschrieben hat und die in `referenced` nicht mehr
    /// vorkommen (kein Clip und kein Undo Schritt nutzt sie). Gibt die Zahl der gelöschten
    /// Dateien zurück. Andere Dateien rührt es nie an. Standard: löscht nichts.
    fn release_unused(&self, _referenced: &std::collections::HashSet<PathBuf>) -> usize {
        0
    }
}

/// Räumt die [`AssetTable`] auf (siehe [`AssetTable::sweep`]) und lässt den `stretcher` die
/// gedehnten Dateien löschen, die danach kein Eintrag mehr nennt. Gibt die Zahl der entfernten
/// Einträge zurück. Der Stretcher bekommt auch dann alle Pfade, wenn nichts entfernt wurde:
/// so merkt er sich, welche seiner Dateien schon ein Projekt genutzt hat.
pub fn sweep_assets(
    assets: &mut AssetTable,
    project: &Project,
    history: &std::collections::BTreeSet<rustdaw_model::AssetId>,
    stretcher: &dyn ClipStretcher,
) -> usize {
    let removed = assets.sweep(project, history);
    stretcher.release_unused(&assets.paths());
    removed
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
    let ratio_ok = ratio.is_finite() && ratio > 0.0;
    let is_audio = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .any(|c| c.id == clip && matches!(c.content, ClipContent::Audio { .. }));
    if !ratio_ok || !is_audio {
        return None;
    }
    let asset = assets.register(AssetInfo {
        path,
        duration_seconds: info.duration_seconds,
        nominal_ticks: length_in_ticks(project, Tick::ZERO, info.duration_seconds),
        peaks: info.peaks,
        detail: info.detail,
    });
    stretch_edit(project, clip, asset, ratio)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use rustdaw_model::{
        AssetId, Clip, ClipContent, Fades, PPQ, Rgb, Tick, Track, TrackId, TrackKind,
    };

    #[test]
    fn the_ratio_is_source_over_project_tempo() {
        let r = stretch_ratio(100.0, 120.0).unwrap();
        assert!((r - 100.0 / 120.0).abs() < 1e-12);
        assert_eq!(stretch_ratio(120.0, 120.0), Some(1.0));
        assert_eq!(stretch_ratio(240.0, 120.0), Some(2.0));
    }

    #[test]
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
    fn a_tempo_in_the_file_name_is_found() {
        assert_eq!(bpm_from_name("loop_128bpm.wav"), Some(128.0));
        assert_eq!(bpm_from_name("Drums 93.5 BPM.wav"), Some(93.5));
        assert_eq!(bpm_from_name("amen-170-bpm"), Some(170.0));
        assert_eq!(bpm_from_name("kick.wav"), None);
        assert_eq!(bpm_from_name("track 7.wav"), None);
        assert_eq!(bpm_from_name("x_20bpm.wav"), None);
    }

    #[test]
    fn the_prefill_prefers_the_name_then_the_estimate() {
        assert_eq!(prefill_bpm("loop_128bpm.wav", Some(100.0)), Some(128.0));
        assert_eq!(prefill_bpm("loop.wav", Some(100.0)), Some(100.0));
        assert_eq!(prefill_bpm("loop.wav", None), None);
    }

    #[test]
    fn planning_registers_the_new_file_and_undo_restores_the_old_one() {
        let mut p = Project::new("T");
        let mut t = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        let original = Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick(0),
            length: Tick(4 * PPQ),
            offset: Tick::ZERO,
            name: "Loop".to_owned(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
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

/// Liest die Eingabe im Fenster ("128", "93,5") als Tempo, 30 bis 300. Komma gilt als Punkt.
pub fn parse_bpm_input(text: &str) -> Option<f64> {
    let bpm: f64 = text.trim().replace(',', ".").parse().ok()?;
    (30.0..=300.0).contains(&bpm).then_some(bpm)
}

/// Text im Eingabefeld für ein Tempo: ganzzahlig ohne Nachkomma, sonst eine Stelle.
pub fn bpm_input_text(bpm: f64) -> String {
    bpm_text(bpm)
}

#[cfg(test)]
mod input_tests {
    use super::*;

    #[test]
    fn the_input_accepts_comma_and_rejects_nonsense() {
        assert_eq!(parse_bpm_input("128"), Some(128.0));
        assert_eq!(parse_bpm_input(" 93,5 "), Some(93.5));
        for bad in ["", "abc", "10", "999", "NaN", "-5"] {
            assert_eq!(parse_bpm_input(bad), None, "{bad}");
        }
        assert_eq!(bpm_input_text(120.0), "120");
        assert_eq!(bpm_input_text(93.54), "93.5");
    }

    // --- Aufräumen (Issue #303) ---

    /// Merkt, was `release_unused` an Pfaden bekam.
    #[derive(Default)]
    struct Recorder(std::sync::Mutex<Vec<std::collections::HashSet<PathBuf>>>);

    impl ClipStretcher for Recorder {
        fn stretch(&self, _: &Path, _: f64, _: StretchAlgo, _: &str) -> Result<PathBuf, String> {
            Err("nicht gebraucht".to_owned())
        }

        fn release_unused(&self, referenced: &std::collections::HashSet<PathBuf>) -> usize {
            self.0.lock().unwrap().push(referenced.clone());
            0
        }
    }

    #[test]
    fn the_sweep_tells_the_stretcher_which_files_are_still_used() {
        let project = Project::new("T");
        let mut assets = AssetTable::new();
        let info = |path: &str| AssetInfo {
            path: PathBuf::from(path),
            duration_seconds: 1.0,
            nominal_ticks: Tick(960),
            peaks: vec![0.5],
            detail: None,
        };
        let old = assets.register(info("/cache/old.wav"));
        let undo = assets.register(info("/cache/undo.wav"));
        let rec = Recorder::default();
        let history = std::collections::BTreeSet::from([undo]);
        let removed = sweep_assets(&mut assets, &project, &history, &rec);
        assert_eq!(
            removed, 1,
            "{old:?} hat keinen Clip und keinen Undo Schritt"
        );
        let calls = rec.0.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0],
            std::collections::HashSet::from([PathBuf::from("/cache/undo.wav")])
        );
        drop(calls);
        // Auch ohne Änderung wird gemeldet, damit der Stretcher "schon genutzt" vermerkt.
        assert_eq!(sweep_assets(&mut assets, &project, &history, &rec), 0);
        assert_eq!(rec.0.lock().unwrap().len(), 2);
        // Der Standard der Schnittstelle löscht nichts.
        assert_eq!(NoStretcher.release_unused(&assets.paths()), 0);
    }
}
